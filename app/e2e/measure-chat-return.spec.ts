import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { attachJson, RUNS, SETS, sampleSets, startChat, summarize, useWords, WAIT_MS, WARMUP } from "./measure";
import { idle, log, open, openedAfterClick, SHAPES, show } from "./measure-chat-fixtures";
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
    const other = await startChat(stack, join(stack.home, "other"), "Other", "hello");
    await idle(stack, other);

    // Gate each append on the previous tab having gone away. The final visit reaches the byte limit.
    const pieces = Array.from(
      { length: WARMUP + RUNS * SETS },
      (_, i) => "\n\nreturn-" + size + "-" + String(i).padStart(4, "0") + "!",
    );
    const initial = bytes - Buffer.byteLength(pieces.join(""));
    const mixed = SHAPES.mixed!.head(initial);
    const prefix = mixed.slice(0, mixed.lastIndexOf("## 제목"));
    const head = prefix + "x".repeat(initial - Buffer.byteLength(prefix));
    const gate = (i: number) => join(folder, "visit-" + i);
    const event = (type: string, value: object) => ({ event: { type, value } });
    const turn = "$turn",
      key = "growing";
    const item = (key: string, text: string, open: boolean) =>
      event("item", { key, turn, open, body: { kind: "answer", questions: [], text } });
    const append = (text: string) => event("append", { key, text });
    const actions = [
      event("accepted", { instruction: "$id" }),
      event("turnStarted", { turn, by: "user", quiet: false }),
      item("greeting", "echo: hello", false),
      { waitFor: gate(-1) },
      item(key, "", true),
      ...head.match(/[\s\S]{1,16384}/gu)!.map(append),
      ...pieces.flatMap((piece, i) => [{ waitFor: gate(i) }, append(piece)]),
      { waitFor: gate(pieces.length) },
      event("closed", { key, status: "done" }),
      event("turnEnded", { turn, end: { type: "completed" } }),
    ];
    writeFileSync(stack.chatScript, JSON.stringify([{ on: "words" }, { on: "instruct", do: actions }]));
    const id = await startChat(stack, folder, "Growing", "hello");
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

    let expected = head;
    let visit = 0;
    const complete = async () => {
      const { items } = await stack.rpc("agents.timeline", { id });
      return items.some((item) => item.open && item.body.kind === "answer" && item.body.text === expected);
    };
    writeFileSync(gate(-1), "");
    await expect.poll(complete, { timeout: WAIT_MS }).toBe(true);
    const sets = await sampleSets(async () => {
      await anchor.click();
      await expect(log(page, other)).toBeVisible();
      await expect(log(page, id)).toHaveCount(0);
      const piece = pieces[visit]!;
      expected += piece;
      writeFileSync(gate(visit++), "");
      await expect.poll(complete, { timeout: WAIT_MS, intervals: [30, 80, 180] }).toBe(true);
      const marker = piece.trim();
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
      return { ms, longest, marker, bytes: Buffer.byteLength(expected) };
    });
    expect(await complete()).toBe(true);
    expect(Buffer.byteLength(expected)).toBe(bytes);
    writeFileSync(gate(pieces.length), "");
    await idle(stack, id);
    await attachJson(
      info,
      "chat-return-" + size,
      summarize(sets, (s) => s.ms),
      { bytes, intact: true, sets },
    );
  });
}
