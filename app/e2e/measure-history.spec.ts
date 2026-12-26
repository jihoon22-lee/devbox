/** Time from the final input event through the 120 ms rest to the first frame with the new result. */
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";
import type { Page } from "@playwright/test";
import { attachJson, RUNS, sampleSets, summarize, WAIT_MS, WARMUP } from "./measure";
import { expect, type Stack, test } from "./support";

test.skip(process.env.DEVBOX_MEASURE !== "1", "측정할 때만 실행한다");

async function seed(stack: Stack) {
  await stack.stopDaemon();
  const path = join(stack.home, "data", "devbox", stack.instance, "devbox.db");
  // The same SQL as chat_history_scale.rs. The daemon owns the migrations and builds its own index.
  execFileSync(
    "python3",
    [
      "-I",
      "-c",
      `
import pathlib, sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    db.executescript(pathlib.Path(sys.argv[2]).read_text(encoding="utf8"))
    assert db.execute("SELECT count(*) FROM agents_items").fetchone() == (30000,)
`,
      path,
      resolve("../crates/cli/tests/support/history_scale.sql"),
    ],
    { timeout: WAIT_MS },
  );
  await stack.startDaemon();
  await expect
    .poll(async () => (await stack.rpc("agents.history", { text: "" })).filling, { timeout: 120_000 })
    .toBe(false);
}

declare global {
  interface Window {
    historyFrame: Promise<number | null>;
  }
}

async function sample(page: Page, text: string, expected: string) {
  const field = page.getByRole("searchbox", { name: "찾는 말" });
  // The previous results remain on screen during the request. Start each trial on the unfiltered list.
  await field.fill("");
  await expect(page.locator("[data-history]").first()).toBeInViewport();
  await expect(page.locator("[data-found]")).toHaveCount(0);
  await field.fill(text.slice(0, -1));
  await field.evaluate(
    (input, { text, expected, wait }) => {
      window.historyFrame = new Promise((resolve) => {
        const timer = setTimeout(() => resolve(null), wait);
        input.addEventListener(
          "input",
          (event) => {
            const at = event.timeStamp;
            const check = () => {
              const row = document.querySelector<HTMLElement>("[data-history]");
              const marks = Array.from(row?.querySelectorAll("mark") ?? [], (mark) => mark.textContent);
              if (row?.dataset.history === expected && text.split(" ").every((word) => marks.includes(word))) {
                const box = row.getBoundingClientRect();
                if (box.height && box.top >= 0 && box.bottom <= innerHeight) {
                  clearTimeout(timer);
                  resolve(performance.now() - at);
                  return;
                }
              }
              if (performance.now() - at < wait) requestAnimationFrame(check);
            };
            requestAnimationFrame(check);
          },
          { once: true },
        );
      });
    },
    { text, expected, wait: WAIT_MS },
  );
  await page.keyboard.insertText(text.slice(-1));
  return page.evaluate(() => window.historyFrame);
}

test("past conversations: last letter to the first matching row", async ({ page, stack }, info) => {
  test.setTimeout(10 * 60_000);
  await seed(stack);
  await stack.agentsPage(page, "history");
  for (const [name, text, first] of [
    ["rare", "물총새", 73],
    ["common", "기록", 1000],
    ["two-words", "바다 달빛", 999],
    ["english", "worker", 1000],
  ] as const) {
    const expected = `a${String(first).padStart(32, "0")}`;
    const summary = summarize(await sampleSets(() => sample(page, text, expected)));
    await attachJson(info, `history-${name}`, { runsPerSet: RUNS, warmup: WARMUP, ...summary });
    expect(summary.deferredSets, name).toBe(0);
  }
});
