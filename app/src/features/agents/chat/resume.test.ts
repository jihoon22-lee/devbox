import { act, cleanup } from "@testing-library/react";
import { cursors, restored } from "./resume";
import { changeVisibility, mountFeed, nextFrame, openRow, timelinePage } from "./testing";
import { empty, keeping, withChanges, withLive } from "./timeline";

let visibility: DocumentVisibilityState = "visible";
beforeEach(() => {
  visibility = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function setVisible(shown: boolean) {
  visibility = shown ? "visible" : "hidden";
  await changeVisibility();
}

test("a cut at the same part replaces live text even if UTF-16 length stays the same", () => {
  const continuation = "same-until-commit";
  const start = { ...openRow(1, "head가나다", 8), continuation };
  const partial = withLive({ ...empty, items: [start] }, [{ position: 1, part: 9, continuation, text: "tail" }]);
  const cut = { ...openRow(1, "head\n…\ntail", 9), continuation };
  const fresh = { ...empty, items: [cut] };
  expect(keeping(partial.next, fresh).items[0]).toBe(cut);
  const bounded = withChanges(partial.next, timelinePage([cut], 9));
  expect(bounded.items[0]).toBe(cut);
  const tail = withLive(bounded, [{ position: 1, part: 10, continuation, text: "!" }]);
  expect(tail.missed).toEqual([]);
  expect(tail.next.items[0]?.body).toMatchObject({ text: "head\n…\ntail!" });
});

test("return cursors count each immutable prefix once across pages and live pieces", () => {
  const encode = vi.spyOn(TextEncoder.prototype, "encode");
  const text = "대".repeat(300_000);
  const held = [{ ...openRow(1, text, 8), continuation: "first" }];
  const resume = cursors(held);
  expect(resume[0]?.bytes).toBe(900_000);
  expect(cursors(held)).toEqual(resume);
  const suffix = { ...openRow(1, "💭", 9), afterPart: 8, continuation: "first" };
  const items = restored(timelinePage([suffix], 7), held, resume)!.items;
  expect(cursors(items)[0]?.bytes).toBe(900_004);
  const live = [{ position: 1, part: 10, continuation: "first", text: "한!" }];
  const { next } = withLive({ ...empty, items }, live);
  expect(cursors(next.items)[0]?.bytes).toBe(900_008);
  expect(cursors([{ ...openRow(1, "other", 10), continuation: "second" }])[0]?.bytes).toBe(5);
  expect(encode.mock.calls.filter(([value]) => (value?.length ?? 0) >= text.length)).toHaveLength(1);
});

test("returning to an open answer asks once and appends only a proven suffix", async () => {
  const chat = await mountFeed();
  const text = "가".repeat(300_000);
  const held = { ...openRow(1, text, 11), continuation: "stream" };
  await chat.reply(timelinePage([held], 7));
  await act(async () => chat.notice(7, [{ position: 1, part: 12, continuation: "stream", text: "ㄱ" }]));
  await nextFrame();
  await setVisible(false);
  await setVisible(true);
  await chat.asked(2);
  expect(chat.params()[1]).toEqual({
    id: "a",
    afterChange: 7,
    limit: 200,
    resume: [{ position: 1, part: 12, bytes: 900003, continuation: "stream" }],
  });
  const update = { ...openRow(1, "🧩", 13), continuation: "stream", afterPart: 12 };
  await act(async () =>
    chat.notice(7, [
      { position: 1, part: 13, text: "🧩", continuation: "stream" },
      { position: 1, part: 14, text: "!", continuation: "stream" },
    ]),
  );
  await chat.reply(timelinePage([update], 7));
  expect(chat.texts()).toEqual([text + "ㄱ🧩!"]);
  expect(chat.params()).toHaveLength(2);
  expect(chat.feed().row(1)).not.toHaveProperty("afterPart");
});

test("a suffix must start at the UTF-8 byte count of the prefix still held by the reader", () => {
  const held = [{ ...openRow(1, "한", 4), continuation: "stream" }];
  const resume = cursors(held);
  const suffix = { ...openRow(1, "글", 5), afterPart: 4, continuation: "stream" };
  const other = [{ ...openRow(1, "a", 4), continuation: "stream" }];
  expect(restored(timelinePage([suffix], 2), other, resume)).toBeUndefined();
});

test.each([
  [4, 3],
  [4, 4.5],
  [0xffff_fffe, 0x1_0000_0000],
  [4, 69],
])("rejects an invalid suffix from part %s through %s", (afterPart, part) => {
  const held = [{ ...openRow(1, "앞", afterPart), continuation: "stream" }];
  const suffix = { ...openRow(1, "끝", part), afterPart, continuation: "stream" };
  expect(restored(timelinePage([suffix], 2), held, cursors(held))).toBeUndefined();
});

test("accepts the entire 64-piece window through the last possible part", () => {
  const afterPart = 0xffff_ffff - 64;
  const held = [{ ...openRow(1, "앞", afterPart), continuation: "stream" }];
  const suffix = { ...openRow(1, "끝".repeat(64), 0xffff_ffff), afterPart, continuation: "stream" };
  const page = restored(timelinePage([suffix], 2), held, cursors(held));
  expect(page?.items[0]?.body).toMatchObject({ text: "앞" + "끝".repeat(64) });
});

test.each(["stream", "part", "turn", "last"])("an ambiguous %s triggers a full read", async (mistake) => {
  const chat = await mountFeed();
  const held = { ...openRow(1, "begin", 4), continuation: "stream" };
  await chat.reply(timelinePage([held], 1));
  await setVisible(false);
  await setVisible(true);
  await chat.asked(2);
  const patch = {
    ...openRow(1, "wrong", mistake === "last" ? 69 : 6),
    afterPart: mistake === "part" ? 3 : 4,
    continuation: mistake === "stream" ? "unrelated" : held.continuation,
    turn: mistake === "turn" ? "unrelated" : held.turn,
  };
  await chat.reply(timelinePage([patch], 2));
  expect(chat.texts()).toEqual(["begin"]);
  await chat.asked(3);
  expect(chat.params()[2]).not.toHaveProperty("resume");
  await chat.reply(timelinePage([openRow(1, "replacement", 1)], 2));
  expect(chat.texts()).toEqual(["replacement"]);
});

test("an older daemon never receives a second resume when it rejects the new option", async () => {
  const chat = await mountFeed();
  const held = { ...openRow(1, "old", 9), continuation: "newer daemon" };
  await chat.reply(timelinePage([held], 6));
  await chat.reconnect();
  await chat.asked(2);
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.timeline", -1).id,
      error: { code: "invalid_params", detail: { reason: "unknown field" } },
    }),
  );
  await chat.asked(3);
  expect(chat.params()[2]).toEqual({ id: "a", afterChange: 6, limit: 200 });
  await chat.reply(timelinePage([], 6));
  await chat.asked(4);
  expect(chat.params()[3]).toEqual({ id: "a", before: 2, limit: 1 });
  await chat.reply(timelinePage([openRow(1, "recovered", 2)], 6));
  expect(chat.texts()).toEqual(["recovered"]);
});

test("a resume error other than unsupported parameters is shown without an automatic request", async () => {
  const chat = await mountFeed();
  const held = { ...openRow(1, "old", 9), continuation: "newer daemon" };
  await chat.reply(timelinePage([held], 6));
  await chat.reconnect();
  await chat.asked(2);
  await act(async () => chat.wire.fail("agents.timeline"));
  expect(chat.feed().status().error).toBeTruthy();
  expect(chat.params()).toHaveLength(2);
});
