import { act, cleanup, render } from "@testing-library/react";
import { createElement } from "react";
import { ChatEditor } from "../chat/ChatEditor";
import { boxText, typeText } from "../chat/testing";
import { appendLast, composingDrafts, draftOf, latestDraft, type Mark, useDrafts } from "./drafts";

afterEach(cleanup);

test("a returned text goes after the draft unless the draft already ends with it", () => {
  expect(appendLast("", "계속")).toBe("계속");
  expect(appendLast("계속해서 고쳐 줘", "계속")).toBe("계속해서 고쳐 줘\n\n계속");
  expect(appendLast("먼저\n", "계속")).toBe("먼저\n\n계속");
  expect(appendLast("먼저\n\n계속", "계속")).toBe("먼저\n\n계속");
  // The end of a longer word is not the text.
  expect(appendLast("그대로계속", "계속")).toBe("그대로계속\n\n계속");
});

const stored = (text: Record<string, string>, marks?: Record<string, Mark>) =>
  JSON.stringify({ state: { text, marks }, version: 0 });
const storedState = () => JSON.parse(localStorage.getItem("devbox.agentDrafts")!).state;
const storedText = () => storedState().text;
/** Another window wrote the drafts. */
function written(before: Record<string, string>, after: Record<string, string>, marks?: Record<string, Mark>) {
  localStorage.setItem("devbox.agentDrafts", stored(after, marks));
  window.dispatchEvent(
    new StorageEvent("storage", {
      key: "devbox.agentDrafts",
      oldValue: stored(before),
      newValue: stored(after, marks),
      storageArea: localStorage,
    }),
  );
}

test.each([
  ["the popout", "the main window"],
  ["the main window", "the popout"],
])("text typed in %s stays when %s types for another task", () => {
  useDrafts.setState({ text: {}, revisions: {} });
  written({}, { a: "저기서 쓴 지시" });
  useDrafts.getState().set("b", "여기서 쓴 지시");
  expect(storedText()).toEqual({ a: "저기서 쓴 지시", b: "여기서 쓴 지시" });
});

test("a draft follows the other window unless this window wrote something else", () => {
  useDrafts.setState({ text: { sent: "계속", mine: "여기서 쓴 글" }, revisions: {} });
  const write = vi.spyOn(Storage.prototype, "setItem");
  written({ sent: "계속", mine: "저기 글" }, { sent: "", mine: "저기서 고친 글", fresh: "새 글" });
  expect(useDrafts.getState().text).toEqual({ sent: "", mine: "여기서 쓴 글", fresh: "새 글" });
  // A send that waits for its answer sees that the box changed.
  expect(useDrafts.getState().revisions.sent).toBe(1);
  // Taking over writes nothing back: the other window's drafts would be overwritten with these.
  expect(write).toHaveBeenCalledTimes(1);
  write.mockRestore();
});

test("a read failure before a late answer is not a deletion", () => {
  useDrafts.getState().set("lost-read", "여기서 쓴 지시");
  const read = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("unavailable");
  });
  try {
    expect(latestDraft("lost-read")).toBe("여기서 쓴 지시");
  } finally {
    read.mockRestore();
  }
});

test("a draft being composed here is not replaced", () => {
  useDrafts.setState({ text: { a: "지시 ㄱ" }, revisions: {} });
  composingDrafts.add("a");
  written({ a: "지시 ㄱ" }, { a: "" });
  expect(useDrafts.getState().text.a).toBe("지시 ㄱ");
  composingDrafts.delete("a");
  written({ a: "지시 ㄱ" }, { a: "" });
  expect(useDrafts.getState().text.a).toBe("");
});

/** The store of another window on the same storage. */
async function otherWindow() {
  vi.resetModules();
  return (await import("./drafts")).useDrafts;
}
const fresh = () => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
};

test("drafts stored before commands were marked are read", async () => {
  localStorage.setItem("devbox.agentDrafts", stored({ a: "/usage 12%", b: "글" }));
  await useDrafts.persist.rehydrate();
  expect(draftOf("a")).toMatchObject({ text: "/usage 12%", command: undefined, origin: "outside" });
  expect(draftOf("b")).toMatchObject({ text: "글", command: undefined, origin: "typed" });
  expect(draftOf("none")).toMatchObject({ text: "", origin: "typed" });
});

test("a mark that was not stored as one is left out", async () => {
  const marks = {
    a: { origin: "typed", name: "review" },
    b: { origin: "else" },
    c: null,
    d: { origin: "typed", name: 5 },
  };
  const text = { a: "/review a", b: "/b", c: "/c", d: "/d", e: "/e" };
  localStorage.setItem("devbox.agentDrafts", JSON.stringify({ state: { text, marks }, version: 0 }));
  await useDrafts.persist.rehydrate();
  expect(["a", "b", "c", "d", "e"].map((id) => [draftOf(id).command, draftOf(id).origin])).toEqual([
    ["review", "typed"],
    [undefined, "outside"],
    [undefined, "outside"],
    [undefined, "typed"],
    [undefined, "outside"],
  ]);
});

test("a mark stays while the first word does", () => {
  fresh();
  const { set, append, appendOnce, write } = useDrafts.getState();
  const now = () => [draftOf("a").command, draftOf("a").origin];
  write("a", "/review a", { name: "review", origin: "typed" });
  append("a", "인용");
  appendOnce("a", "로그");
  set("a", appendLast(draftOf("a").text, "되돌린 글"));
  expect(draftOf("a").text).toBe("/review a\n인용\n로그\n\n되돌린 글");
  expect(now()).toEqual(["review", "typed"]);
  set("a", "/reviewer a");
  expect(now()).toEqual([undefined, "outside"]);
  set("a", "");
  expect(now()).toEqual([undefined, "typed"]);
  set("a", appendLast("", "/review a"));
  expect(now()).toEqual([undefined, "outside"]);
});

test("the mark of a name with spaces stays while the whole name does", () => {
  fresh();
  const { set, write } = useDrafts.getState();
  write("a", "/My Skill a", { name: "My Skill", origin: "typed" });
  expect(draftOf("a").command).toBe("My Skill");
  set("a", "/My Skill b");
  expect(draftOf("a")).toMatchObject({ command: "My Skill", origin: "typed" });
  for (const text of ["/My Skills b", "/My other"]) {
    write("a", "/My Skill a", { name: "My Skill", origin: "typed" });
    set("a", text);
    expect(draftOf("a")).toMatchObject({ command: undefined, origin: "outside" });
  }
});

test("a mark of a list that came later is known in this window only and is no other version", async () => {
  fresh();
  const { write } = useDrafts.getState();
  const late: Mark = { name: "review", origin: "typed", late: true };
  write("a", "/review a", { origin: "typed" });
  write("a", "/review a", late);
  expect(draftOf("a")).toEqual({ text: "/review a", command: "review", origin: "typed", late: true, version: 1 });
  expect(storedState().marks).toEqual({ a: { origin: "typed" } });
  // An undo that brings it back is an edit. Another window still has to wait for its own list.
  write("a", "/review ab", { name: "review", origin: "typed" });
  write("a", "/review a", late);
  expect(draftOf("a")).toMatchObject({ late: true, version: 3 });
  expect((await otherWindow()).getState()).toMatchObject({
    text: { a: "/review a" },
    marks: { a: { origin: "typed" } },
  });
  expect((await otherWindow()).getState().marks.a?.name).toBeUndefined();
});

test("each change is another version of its own draft", () => {
  fresh();
  const { set, write } = useDrafts.getState();
  expect(draftOf("a").version).toBe(0);
  set("a", "글");
  write("a", "글", { origin: "typed" });
  expect([draftOf("a").version, draftOf("b").version]).toEqual([2, 0]);
});

test("a text is read with the line breaks a text box has", () => {
  fresh();
  useDrafts.getState().set("a", "로그\r\n50%\r100%");
  expect(draftOf("a").text).toBe("로그\n50%\n100%");
});

test("a_popout_keeps_other_drafts", async () => {
  fresh();
  useDrafts.getState().set("a", "옛 글");
  const popout = await otherWindow();
  expect(popout.getState().text).toEqual({ a: "옛 글" });
  // The `storage` event is still on its way.
  useDrafts.getState().write("a", "/review 새 글", { name: "review", origin: "typed" });
  popout.getState().set("b", "여기서 쓴 지시");
  expect(storedState()).toEqual({
    text: { a: "/review 새 글", b: "여기서 쓴 지시" },
    stamps: { a: expect.any(String), b: expect.any(String) },
    marks: { a: { name: "review", origin: "typed" } },
  });
});

test("a storage that was emptied gets back all that this window holds", () => {
  fresh();
  useDrafts.getState().set("a", "첫째");
  localStorage.clear();
  useDrafts.getState().set("b", "둘째");
  expect(storedText()).toEqual({ a: "첫째", b: "둘째" });
});

test("an empty draft leaves nothing in the storage, an older one neither", () => {
  fresh();
  written({}, { sent: "", old: "먼저 쓴 글" }, { sent: { origin: "typed" } });
  useDrafts.getState().write("a", "/review a", { name: "review", origin: "typed" });
  expect(storedState()).toEqual({
    text: { old: "먼저 쓴 글", a: "/review a" },
    stamps: { a: expect.any(String) },
    marks: { a: { name: "review", origin: "typed" } },
  });
  useDrafts.getState().set("a", "");
  expect(storedState()).toEqual({ text: { old: "먼저 쓴 글" }, marks: {} });
});

const editorOf = (task: string) =>
  render(createElement(ChatEditor, { task, placeholder: "", commands: [], onSubmit: () => {} }));

test("another_window_keeps_the_mark", () => {
  fresh();
  const review: Mark = { name: "review", origin: "typed" };
  editorOf("a");
  act(() => typeText("/re"));
  act(() => written({ a: "/re" }, { a: "/review " }, { a: review }));
  expect(boxText()).toBe("/review ");
  expect(draftOf("a")).toMatchObject({ text: "/review ", command: "review" });
  // The same text with another mark comes too.
  act(() => written({ a: "/review " }, { a: "/review " }, { a: { origin: "outside" } }));
  expect(draftOf("a")).toMatchObject({ command: undefined, origin: "outside" });
  act(() => written({ a: "/review " }, { a: "/review " }, { a: review }));
  // Nothing of it is written back.
  expect(storedState().marks).toEqual({ a: review });
  act(() => typeText("a"));
  expect(storedState()).toEqual({ text: { a: "/review a" }, marks: { a: review }, stamps: { a: expect.any(String) } });
});

test("a_text_sent_in_another_window_goes_away", () => {
  fresh();
  editorOf("a");
  act(() => typeText("보낼 글"));
  act(() => written({ a: "보낼 글" }, { a: "" }));
  expect(boxText()).toBe("");
  act(() => typeText("보낼 글"));
  act(() => typeText(" 고침"));
  act(() => written({ a: "보낼 글" }, { a: "" }));
  expect(boxText()).toBe("보낼 글 고침");
  expect(draftOf("a").text).toBe("보낼 글 고침");
});
