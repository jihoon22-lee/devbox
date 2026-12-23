import { writeFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import { expect, test } from "./support";

// Compares builds, so it checks no limit and the normal E2E run skips it. Set DEVBOX_MEASURE=1 to run it.
test.skip(!process.env.DEVBOX_MEASURE, "측정할 때만 실행한다");

const SETS = 3;
const RUNS = 30;
const WARMUP = 3;
const WAIT_MS = 30_000;
const PANE = "[data-terminal-page] [data-terminal-session]";

declare global {
  interface Window {
    newShellPressedAt: number;
  }
}

/** The value at the rounded-up rank, as the performance plan defines p95. */
const percentile = (values: number[], share: number) =>
  values.toSorted((a, b) => a - b)[Math.ceil(values.length * share) - 1] ?? Number.NaN;

/** Waits until a pane is attached and has the keyboard. Returns its session and that time on the page's clock. */
async function livePane(page: Page, wanted: { id?: string; not?: string }) {
  const pane = await page.waitForFunction(
    ({ selector, id, not }) => {
      for (const element of document.querySelectorAll<HTMLElement>(selector)) {
        const session = element.dataset.terminalSession;
        if (!session || (id && session !== id) || session === not) continue;
        if (element.querySelector('[role="status"]') || !element.contains(document.activeElement)) continue;
        return { session, at: performance.now() };
      }
      return null;
    },
    { selector: PANE, ...wanted },
    { timeout: WAIT_MS },
  );
  const value = await pane.jsonValue();
  if (!value) throw new Error("The pane was not ready");
  return value;
}

/** Resolves with the page's clock when `text` is on the pane's screen. Start it before typing. */
const outputShown = (page: Page, session: string, text: string) =>
  page.evaluate(
    ({ selector, session, text, wait }) =>
      new Promise<number>((resolve, reject) => {
        const rows = document.querySelector(`${selector}[data-terminal-session="${session}"] .xterm-rows`);
        if (!rows) {
          reject(new Error("The pane has no rows"));
          return;
        }
        const check = () => {
          if (!rows.textContent?.includes(text)) return;
          observer.disconnect();
          clearTimeout(timer);
          resolve(performance.now());
        };
        const observer = new MutationObserver(check);
        const timer = setTimeout(() => {
          observer.disconnect();
          reject(new Error("The output did not appear"));
        }, wait);
        observer.observe(rows, { childList: true, characterData: true, subtree: true });
        check();
      }),
    { selector: PANE, session, text, wait: WAIT_MS },
  );

test("time from Ctrl+Shift+T to the first output of a new shell", async ({ page, stack }, info) => {
  test.setTimeout(20 * 60_000);
  await page.addInitScript(() => {
    window.newShellPressedAt = 0;
    window.addEventListener(
      "keydown",
      (event) => {
        if (event.ctrlKey && event.shiftKey && event.code === "KeyT") window.newShellPressedAt = performance.now();
      },
      true,
    );
  });
  await page.goto(`/terminal?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.getByRole("button", { name: "새 터미널", exact: true }).click();
  // This shell stays open, so every measured request starts beside an active pane.
  const anchor = (await livePane(page, {})).session;
  let count = 1000;
  const measure = async () => {
    await livePane(page, { id: anchor });
    count += 1;
    await page.evaluate(() => {
      window.newShellPressedAt = 0;
    });
    await page.keyboard.press("Control+Shift+T");
    const { session, at: readyAt } = await livePane(page, { not: anchor });
    // The typed text is not the output: the shell adds the numbers.
    const [outputAt] = await Promise.all([
      outputShown(page, session, `m${count}`),
      page.keyboard.type(`echo m$((${count - 1}+1))\n`),
    ]);
    const pressedAt = await page.evaluate(() => window.newShellPressedAt);
    if (!pressedAt) throw new Error("The shortcut was not seen");
    await stack.rpc("terminal.close", { id: session });
    await expect(page.locator(`${PANE}[data-terminal-session="${session}"]`)).toHaveCount(0);
    return { ready: readyAt - pressedAt, output: outputAt - pressedAt };
  };
  for (let run = 0; run < WARMUP; run++) await measure();
  const sets = [];
  for (let set = 0; set < SETS; set++) {
    const samples = [];
    for (let run = 0; run < RUNS; run++) samples.push(await measure());
    const outputs = samples.map((sample) => sample.output);
    sets.push({ p50: percentile(outputs, 0.5), p95: percentile(outputs, 0.95), samples });
  }
  const summary = {
    runsPerSet: RUNS,
    medianP50: percentile(
      sets.map((set) => set.p50),
      0.5,
    ),
    medianP95: percentile(
      sets.map((set) => set.p95),
      0.5,
    ),
    sets,
  };
  const path = info.outputPath("new-shell.json");
  writeFileSync(path, `${JSON.stringify(summary, null, 2)}\n`);
  await info.attach("new-shell", { path, contentType: "application/json" });
});
