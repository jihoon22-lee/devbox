import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { attachJson, sampleSets, startChat, summarize, useWords, WAIT_MS } from "./measure";
import { idle, log, open, openedAfterClick, SHAPES, show, submit } from "./measure-chat-fixtures";
import { expect, test } from "./support";

test.skip(process.env.DEVBOX_MEASURE !== "1", "측정할 때만 실행한다");

declare global {
  interface Window {
    returnLongTasks: PerformanceEntry[];
  }
}

for (const [size, bytes] of [
  ["100KiB", 100 * 1024],
  ["1MiB", 1024 * 1024],
] as const) {
  test("return to a growing answer of " + size, async ({ page, stack }, info) => {
    test.setTimeout(20 * 60_000);
    useWords(stack);
    const folder = join(stack.home, "return");
    const id = await startChat(stack, folder, "Growing", "hello");
    const other = await startChat(stack, join(stack.home, "other"), "Other", "hello");
    await idle(stack, id);
    await idle(stack, other);
    await page.addInitScript(() => {
      addEventListener(
        "click",
        (event) => {
          window.chatPressedAt = event.timeStamp;
        },
        true,
      );
      window.returnLongTasks = [];
      new PerformanceObserver((list) => window.returnLongTasks.push(...list.getEntries())).observe({
        type: "longtask",
      });
    });
    await open(page, stack);
    const keep = async () => {
      const selected = page.locator('[data-tab-id][aria-selected="true"], [data-tab-id]:has([aria-selected="true"])');
      await selected.dblclick();
      const key = await selected.getAttribute("data-tab-id");
      if (!key) throw Error("Missing chat tab");
      return page.locator(`[data-tab-id="${key}"][role="tab"], [data-tab-id="${key}"] [role="tab"]`);
    };
    await show(page, id, "Growing", "echo: hello");
    const target = await keep();
    await show(page, other, "Other", "echo: hello");
    const anchor = await keep();
    await expect(log(page, id)).toHaveCount(0);

    // Grow off screen to the exact size once. Empty pieces keep the same
    // answer open, without changing the amount to render on successive visits.
    const marker = "return-end-" + size;
    const last = "\n\n" + marker;
    const mixed = SHAPES.mixed!.head(bytes - Buffer.byteLength(last));
    const prefix = mixed.slice(0, mixed.lastIndexOf("## 제목"));
    const head = prefix + "x".repeat(bytes - Buffer.byteLength(prefix + last)) + last;
    writeFileSync(join(folder, "answer.json"), JSON.stringify({ head, tail: Array(1200).fill(""), every: 1000 }));
    await submit(stack, id, "say: answer.json");
    const complete = async () => {
      const { items } = await stack.rpc("agents.timeline", { id });
      return items.some((item) => item.open && item.body.kind === "answer" && item.body.text === head);
    };
    await expect.poll(complete, { timeout: WAIT_MS }).toBe(true);
    const sets = await sampleSets(async () => {
      await anchor.click();
      await expect(log(page, other)).toBeVisible();
      await expect(log(page, id)).toHaveCount(0);
      const [ms] = await Promise.all([openedAfterClick(page, id, marker), target.click()]);
      if (ms === null) throw Error("The last line and editable composer did not appear");
      const longest = await page.evaluate(() =>
        Math.max(
          0,
          ...window.returnLongTasks
            .splice(0)
            .filter((e) => e.startTime + e.duration >= window.chatPressedAt)
            .map((e) => e.duration),
        ),
      );
      return { ms, longest };
    });
    expect(await complete()).toBe(true);
    await attachJson(
      info,
      "chat-return-" + size,
      summarize(sets, (s) => s.ms),
      { bytes, sets },
    );
  });
}
