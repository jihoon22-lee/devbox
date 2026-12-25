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
    const [{ useQueueEdits: edits }, { useDrafts }] = await Promise.all([
      import("./queueEditing"),
      import("../detail/drafts"),
    ]);
    return { edits, drafts: useDrafts, held: () => edits.getState().edits };
  }
  beforeEach(() => localStorage.clear());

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
    there.edits.getState().set("a", second);
    here.edits.getState().set("a");
    expect((await anew()).held()).toEqual({ a: second, c: edit });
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
