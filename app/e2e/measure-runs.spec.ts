import { loadavg } from "node:os";
import { setTimeout as delay } from "node:timers/promises";
import type { Page } from "@playwright/test";
import { attachJson, percentile, RUNS, sampleSets, WAIT_MS, WARMUP } from "./measure";
import { expect, test } from "./support";

// Compares builds, so it checks no limit and the normal E2E run skips it. Set DEVBOX_MEASURE=1 to run it.
test.skip(!process.env.DEVBOX_MEASURE, "측정할 때만 실행한다");

const DEFINITIONS = 20;
/** A row is found by the name its definition has, which every build of the list shows. */
const ROW = /^measured-row-\d\d$/;
const VISIT_MS = 60_000;
/** Longer than the slowest poll of either section, so a window starts among its steady reads. */
const SETTLE_MS = 6_000;

declare global {
  interface Window {
    runsPressedAt: number;
  }
}

/** When and on how busy a machine something was taken. */
const moment = () => ({ at: new Date().toISOString(), load: loadavg() });

const section = (page: Page, label: string) =>
  page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name: label, exact: true });

/** Resolves with the time from the next click to the first screen update with a definition's row in sight. */
const timeToRow = (page: Page) =>
  page.evaluate(
    ({ source, wait }) =>
      new Promise<number>((resolve, reject) => {
        window.runsPressedAt = 0;
        const name = new RegExp(source);
        const inSight = () =>
          [...document.querySelectorAll('aside[aria-label="목록"] *')].some((element) => {
            if (element.children.length || !name.test(element.textContent ?? "")) return false;
            const box = element.getBoundingClientRect();
            return box.height > 0 && box.bottom > 0 && box.top < innerHeight;
          });
        const check = () => {
          if (!window.runsPressedAt || !inSight()) return;
          observer.disconnect();
          clearTimeout(timer);
          requestAnimationFrame(() => resolve(performance.now() - window.runsPressedAt));
        };
        const observer = new MutationObserver(check);
        const timer = setTimeout(() => {
          observer.disconnect();
          reject(new Error("No definition row appeared"));
        }, wait);
        observer.observe(document, { childList: true, characterData: true, attributes: true, subtree: true });
      }),
    { source: ROW.source, wait: WAIT_MS },
  );

test("how fast the run list opens and how often each section asks docker and systemctl", async ({
  page,
  stack,
}, info) => {
  test.setTimeout(20 * 60_000);
  const projectId = await stack.gammaProjectId();
  for (let number = 1; number <= DEFINITIONS; number++) {
    await stack.rpc("runtime.define", {
      projectId,
      saveTo: "thisPc",
      def: {
        kind: "task",
        id: `measured-row-${String(number).padStart(2, "0")}`,
        command: "true",
        cwd: null,
        env: {},
        target: "linux",
        dependsOn: [],
        worktree: null,
        secrets: [],
      },
    });
  }
  await page.addInitScript((id) => {
    localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 }));
    window.runsPressedAt = 0;
    addEventListener(
      "click",
      (event) => {
        window.runsPressedAt = event.timeStamp;
      },
      true,
    );
  }, projectId);
  await page.goto(`/terminal?gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  const rows = page.getByRole("complementary", { name: "목록" }).getByText(ROW);

  const measure = async () => {
    await section(page, "터미널").click();
    await expect(rows).toHaveCount(0);
    const taken = moment();
    const [ms] = await Promise.all([timeToRow(page), section(page, "실행").click()]);
    if (!(ms > 0)) throw new Error(`Bad time: ${ms}`);
    return { ms, ...taken };
  };
  const sets = (await sampleSets(measure)).map((samples) => {
    const times = samples.map((sample) => sample.ms);
    return { p50: percentile(times, 0.5), p95: percentile(times, 0.95), samples };
  });
  await attachJson(info, "runs-open", {
    definitions: DEFINITIONS,
    runsPerSet: RUNS,
    warmup: WARMUP,
    medianP50: percentile(
      sets.map((set) => set.p50),
      0.5,
    ),
    medianP95: percentile(
      sets.map((set) => set.p95),
      0.5,
    ),
    sets,
  });

  // The fixture's systemctl answers the listing of user services with nothing: no name of this PC's units.
  const listed = stack.calls("systemctl").length;
  expect((await stack.rpc("observe.units", {})).items.length).toBe(0);
  // A list that reads the user services may add lines of its own meanwhile.
  expect(stack.calls("systemctl").length).toBeGreaterThan(listed);

  /** Calls made while the section stays on screen, docker's also by their arguments. */
  const visit = async () => {
    await delay(SETTLE_MS);
    const before = { docker: stack.calls("docker").length, systemctl: stack.calls("systemctl").length };
    const started = moment();
    await delay(VISIT_MS);
    const docker = stack.calls("docker").slice(before.docker);
    const byArguments: Record<string, number> = {};
    for (const call of docker) byArguments[call] = (byArguments[call] ?? 0) + 1;
    return {
      docker: docker.length,
      systemctl: stack.calls("systemctl").length - before.systemctl,
      byArguments,
      started,
      ended: moment(),
    };
  };
  await section(page, "터미널").click();
  await expect(rows).toHaveCount(0);
  const terminal = await visit();
  await section(page, "실행").click();
  await expect(rows.first()).toBeVisible();
  const runs = await visit();
  await attachJson(info, "runs-calls", { visitMs: VISIT_MS, terminal, runs });
});
