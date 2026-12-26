import type { ChatContent, QueuedInstruction } from "../../../rpc/gen/rpc";
import { contentKey } from "./content";
import { editPlace, type QueueEditing, queueOrder, useQueueEdits } from "./queueEditing";

const text = (value: string): ChatContent => ({ type: "text", text: value });
const item = (over: Partial<QueuedInstruction> = {}): QueuedInstruction => ({
  id: "i",
  content: text("처음"),
  state: "queued",
  reason: null,
  version: 3,
  atMs: 1,
  ...over,
});
const editing = (value: string, over: Partial<QueueEditing> = {}): QueueEditing => ({
  instruction: "i",
  original: contentKey(text("처음")),
  text: value,
  ...over,
});
const edit = editing("고친 글");
const others = [item({ id: "other", content: text("고친 글") })];

describe("editPlace, of an instruction in the list", () => {
  test.each(["queued", "refused"] as const)("%s with the text the edit began with: open", (state) => {
    expect(editPlace(edit, [...others, item({ state })], "reading", undefined)).toEqual({ state: "open", version: 3 });
  });

  test("a text that is not edited yet is open, not saved", () => {
    expect(editPlace(editing("처음"), [item()], "reading", undefined)).toEqual({ state: "open", version: 3 });
  });

  test("with my text: saved", () => {
    expect(editPlace(edit, [item({ content: text("고친 글"), version: 4 })], "reading", undefined)).toEqual({
      state: "saved",
    });
    // Blanks around it do not go out.
    expect(editPlace(editing(" 고친 글\n"), [item({ content: text("고친 글") })], "reading", undefined)).toEqual({
      state: "saved",
    });
  });

  test("with a third text: changed, with that text and its version", () => {
    const content = text("남의 글");
    expect(editPlace(edit, [item({ content, version: 5 })], "reading", undefined)).toEqual({
      state: "changed",
      version: 5,
      content,
    });
  });

  test("the same letters as a command are another content", () => {
    const content: ChatContent = { type: "command", name: "review", args: "a" };
    const mine = editing("/review a", { command: "review" });
    expect(editPlace(mine, [item({ content })], "reading", undefined)).toEqual({ state: "saved" });
    expect(editPlace(editing("/review a"), [item({ content })], "reading", undefined)).toMatchObject({
      state: "changed",
    });
  });

  test("one that was to go out and came back is open again under its new version", () => {
    expect(editPlace(edit, [item({ state: "sending", version: 4 })], "reading", undefined)).toEqual({
      state: "sending",
    });
    expect(editPlace(edit, [item({ version: 5 })], "reading", undefined)).toEqual({ state: "open", version: 5 });
  });

  test.each(["sending", "unknown"] as const)("%s", (state) => {
    expect(editPlace(edit, [item({ state })], "reading", undefined)).toEqual({ state });
    // Saved, the answer lost, and on its way already: offered again it would go out twice.
    expect(editPlace(edit, [item({ state, content: text("고친 글") })], "reading", undefined)).toEqual({
      state: "saved",
    });
  });
});

describe("editPlace, of an instruction that is not in the list", () => {
  test("sent with my text: saved", () => {
    expect(editPlace(edit, others, "sent", "고친 글")).toEqual({ state: "saved" });
    // The conversation shows a command as it is read.
    const command = editing("/review  a b", { command: "review" });
    expect(editPlace(command, [], "sent", "/review a b")).toEqual({ state: "saved" });
  });

  test.each([["처음"], [undefined]])("sent with another text or one that is not known: %s", (sentText) => {
    expect(editPlace(edit, [], "sent", sentText)).toEqual({ state: "sent" });
  });

  test.each([
    ["reading", "checking"],
    ["notSent", "removed"],
    ["unsure", "unsure"],
  ] as const)("%s: %s", (gone, state) => {
    expect(editPlace(edit, [], gone, undefined)).toEqual({ state });
  });
});

test("a text that is not edited is not kept once its instruction cannot be edited", () => {
  const mine = editing(" 처음\n");
  for (const state of ["sending", "unknown"] as const)
    expect(editPlace(mine, [item({ state })], "reading", undefined)).toEqual({ state: "saved" });
  for (const gone of ["reading", "sent", "notSent", "unsure"] as const)
    expect(editPlace(mine, [], gone, undefined)).toEqual({ state: "saved" });
});

test("the unconfirmed ones stand first, each group as it came", () => {
  const list = [
    item({ id: "a" }),
    item({ id: "b", state: "unknown" }),
    item({ id: "c", state: "sending" }),
    item({ id: "d", state: "unknown" }),
    item({ id: "e", state: "refused" }),
  ];
  expect(queueOrder(list).map(({ id }) => id)).toEqual(["b", "d", "a", "c", "e"]);
  expect(list.map(({ id }) => id)).toEqual(["a", "b", "c", "d", "e"]);
});

test("one edit for each task", () => {
  const { set } = useQueueEdits.getState();
  const second = editing("둘째");
  set("a", edit);
  set("b", second);
  expect(useQueueEdits.getState().edits).toEqual({ a: edit, b: second });
  set("a");
  expect(useQueueEdits.getState().edits).toEqual({ b: second });
  set("b");
});

describe("an edit that is not finished", () => {
  /** A window that is opened now, or loaded again, on the same storage. */
  async function anew() {
    vi.resetModules();
    const add = vi.spyOn(window, "addEventListener");
    const [{ useQueueEdits: edits }, { useDrafts, composingDrafts, useSending }] = await Promise.all([
      import("./queueEditing"),
      import("../detail/drafts"),
    ]);
    const heard = add.mock.calls.flatMap(([type, listener]) => (type === "storage" ? [listener] : []));
    add.mockRestore();
    // Only `does` tells it something, and only of another window.
    for (const each of heard) window.removeEventListener("storage", each);
    const tell = (event: StorageEvent) => {
      for (const each of heard as ((event: StorageEvent) => void)[]) each(event);
    };
    const { set } = edits.getState();
    return { edits, set, tell, drafts: useDrafts, composingDrafts, useSending, held: () => edits.getState().edits };
  }
  type Opened = Awaited<ReturnType<typeof anew>>;
  /** What `by` stores is told to the `others`, and what they store then to `by`. */
  function does(by: Opened, act: () => void, ...others: Opened[]) {
    const oldValue = localStorage.getItem("devbox.agentDrafts");
    act();
    const newValue = localStorage.getItem("devbox.agentDrafts");
    if (oldValue === newValue) return;
    const event = new StorageEvent("storage", { key: "devbox.agentDrafts", oldValue, newValue });
    for (const each of others) {
      const rest = [by, ...others].filter((other) => other !== each);
      does(each, () => each.tell(event), ...rest);
    }
  }
  /** One window edits, and another was opened meanwhile. */
  async function two() {
    const first = await anew();
    first.set("a", edit);
    const second = await anew();
    expect(second.held()).toEqual({ a: edit });
    return [first, second] as const;
  }
  const longer = editing("고친 글을 더 길게");
  beforeEach(() => localStorage.clear());

  test("opening a row in a window that predates the edit adopts the shared text and pictures", async () => {
    const a = await anew();
    const b = await anew();
    const original = { ...editing("처음"), images: ["1", "2"] };
    const mine = { ...original, text: "내가 쓴 글", images: ["2"] };
    does(a, () => a.set("a", original), b);
    does(a, () => a.set("a", mine), b);
    expect(b.held().a).toBeUndefined();
    does(b, () => b.set("a", original), a);
    expect(b.held().a).toEqual(mine);
    expect(a.held().a).toEqual(mine);
    expect((await anew()).held().a).toEqual(mine);
  });

  test("a second row cannot replace unfinished writing from a closed window", async () => {
    const a = await anew();
    const b = await anew();
    const original = editing("처음", {
      original: contentKey({ type: "text", text: "처음", images: ["1", "2"] }),
      images: ["1", "2"],
    });
    const mine = { ...original, text: "내가 쓴 글", images: ["2"] };
    does(a, () => a.set("a", original), b);
    does(a, () => a.set("a", mine), b);
    expect(b.held().a).toBeUndefined();
    // A is closed now. Only storage can tell B which edit to keep.
    b.set("a", editing("둘째", { instruction: "j", original: contentKey(text("둘째")) }));
    expect(b.held().a).toEqual(mine);
    expect((await anew()).held().a).toEqual(mine);
  });

  test("a picture removal alone reaches another window and survives stale writes and closes", async () => {
    const a = await anew();
    const both = { ...edit, images: ["1", "2"] };
    const one = { ...edit, images: ["2"] };
    a.set("a", both);
    const b = await anew();
    const stale = await anew();
    const late = await anew();
    does(a, () => a.set("a", one), b);
    expect(b.held().a).toEqual(one);
    stale.set("a", { ...both, text: "새 글" });
    late.set("a");
    expect((await anew()).held().a?.images).toEqual(["2"]);
  });

  test("is there again after a reload, as the text of the writing box is", async () => {
    const window = await anew();
    window.drafts.getState().set("a", "초안");
    window.edits.getState().set("a", edit);
    window.edits.getState().set("b", editing("/review b", { command: "review" }));
    window.drafts.getState().set("b", "다른 초안");
    const next = await anew();
    expect(next.held()).toEqual({ a: edit, b: editing("/review b", { command: "review" }) });
    expect(next.drafts.getState().text).toEqual({ a: "초안", b: "다른 초안" });
  });

  test("leaves nothing behind once it is closed", async () => {
    const window = await anew();
    window.edits.getState().set("a", edit);
    window.edits.getState().set("a");
    expect((await anew()).held()).toEqual({});
    expect(JSON.parse(localStorage.getItem("devbox.agentDrafts")!).state.edits).toEqual({});
  });

  test("of another window stays: only the one that is closed here goes", async () => {
    const [here, there] = [await anew(), await anew()];
    here.edits.getState().set("a", edit);
    here.edits.getState().set("c", edit);
    const second = editing("둘째", { instruction: "j" });
    there.set("a", edit);
    there.set("a");
    there.edits.getState().set("a", second);
    here.edits.getState().set("a");
    expect((await anew()).held()).toEqual({ a: second, c: edit });
  });

  test("is not lost when a window that was opened meanwhile closes its box", async () => {
    const [first, second] = await two();
    does(first, () => first.set("a", longer), second);
    expect(second.held()).toEqual({ a: longer });
    does(second, () => second.set("a"), first);
    expect([first.held(), second.held()]).toEqual([{ a: longer }, {}]);
    // The first one is loaded again before the next letter.
    expect((await anew()).held()).toEqual({ a: longer });
  });

  test("is not lost either when that window was not told of the last letters yet", async () => {
    const [first, second] = await two();
    first.set("a", longer);
    second.set("a");
    expect((await anew()).held()).toEqual({ a: longer });
  });

  test("is not offered any more by a window that was opened meanwhile, once it is saved", async () => {
    const [first, second] = await two();
    does(first, () => first.set("a", longer), second);
    does(first, () => first.set("a"), second);
    expect(second.held()).toEqual({});
    expect((await anew()).held()).toEqual({});
  });

  test("goes on to another instruction in a window that only shows it", async () => {
    const [first, second] = await two();
    const other = editing("둘째", { instruction: "j" });
    does(
      first,
      () => {
        first.set("a");
        first.set("a", other);
      },
      second,
    );
    expect(second.held()).toEqual({ a: other });
    // One that is begun later is shown where it was begun.
    does(first, () => first.set("b", edit), second);
    expect(second.held()).toEqual({ a: other });
  });

  test("stays open where it was begun as well, whatever becomes of the other one", async () => {
    const [first, second] = await two();
    second.set("a", edit);
    does(first, () => first.set("a"), second);
    expect(second.held()).toEqual({ a: edit });
    expect((await anew()).held()).toEqual({ a: edit });
    const other = editing("둘째", { instruction: "j" });
    does(first, () => first.set("a", other), second);
    expect([first.held(), second.held()]).toEqual([{ a: edit }, { a: edit }]);
    expect((await anew()).held().a).toEqual(edit);
  });

  test("keeps what was written here when the other window writes on in a text of its own", async () => {
    const [first, second] = await two();
    const mine = editing("여기서 고친 글");
    second.set("a", mine);
    first.set("a", longer);
    does(first, () => first.set("a", editing("더 길게 고친 글")), second);
    expect(second.held()).toEqual({ a: mine });
  });

  test("is not changed under a syllable that is being composed, or while it is being saved", async () => {
    const [first, second] = await two();
    second.composingDrafts.add("a/i");
    does(first, () => first.set("a", longer), second);
    expect(second.held()).toEqual({ a: edit });
    second.composingDrafts.clear();
    const third = await anew();
    third.useSending.setState({ keys: { "a/i": true } });
    does(first, () => first.set("a"), third);
    expect(third.held()).toEqual({ a: longer });
  });

  test("that was not stored as one is left out", async () => {
    const edits = { a: edit, b: null, c: { instruction: "i", text: "글" }, d: { ...edit, command: 5 }, e: "글" };
    localStorage.setItem("devbox.agentDrafts", JSON.stringify({ state: { text: { a: "초안" }, edits }, version: 0 }));
    const window = await anew();
    const { command: _, ...plain } = { ...edit, command: undefined };
    expect(window.held()).toEqual({ a: edit, d: plain });
    expect(window.drafts.getState().text).toEqual({ a: "초안" });
    localStorage.setItem("devbox.agentDrafts", "{");
    expect((await anew()).held()).toEqual({});
  });
});
