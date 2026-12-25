import { EditorState, type Extension, StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import type { MenuItem } from "../../../ui";
import { watchComposition } from "../../documents/composition";
import { createSlot } from "../database/slot";
import { blocks, hiddenFolds } from "../editor/blocks";
import { noteHost } from "../editor/guard";
import { refusalText } from "./plan";
import { blockItems } from "./run";
import { blockIn, inLine, lines, open } from "./test-notes";

const views: EditorView[] = [];
afterEach(() => {
  for (const view of views.splice(0)) view.destroy();
});

/** An editor with the note, and the menu of the block that `needle` is in, or of the one at the cursor. */
function menuOf(marked: string, needle?: string, more: Extension = []) {
  const say = vi.fn();
  const copy = vi.fn();
  const host = {
    database: createSlot(),
    newDatabase() {},
    source() {},
    render: async () => document.createDocumentFragment(),
    copy,
    docId: () => "note",
    leave() {},
    follow() {},
    say,
    menu() {},
  };
  const state = open(marked).update({
    effects: StateEffect.appendConfig.of([watchComposition, noteHost.of(host), more]),
  }).state;
  const view = new EditorView({ parent: document.body, state });
  views.push(view);
  const items = blockItems(view, blockIn(view.state, needle));
  const choose = (...path: string[]) => {
    let [found, list]: [MenuItem | undefined, MenuItem[]] = [undefined, items];
    for (const label of path) {
      found = list.find((item) => item.label === label);
      list = found?.items ?? [];
    }
    if (!found) throw new Error(`Not in the menu: ${path.join(" > ")}`);
    found.onSelect();
  };
  const read = () => {
    const { from, to } = view.state.selection.main;
    const text = view.state.doc.toString();
    return inLine(`${text.slice(0, from)}¦${from === to ? "" : `${text.slice(from, to)}¦`}${text.slice(to)}`);
  };
  return { view, say, items, choose, read, copy };
}
const labels = (items: MenuItem[] | undefined) => items?.map(({ label }) => label);

const TYPES = "유형 바꾸기";
const [UP, DOWN, DEEPER, BACK] = ["위로 옮기기", "아래로 옮기기", "들여쓰기", "내어쓰기"];

test("the menu of a text between two others has every command with its key", () => {
  const { items } = menuOf("하나⏎⏎둘¦⏎⏎셋⏎");
  expect(items.map(({ label, shortcut, danger }) => [label, shortcut?.join("+"), danger])).toEqual([
    [TYPES, undefined, undefined],
    [UP, "Alt+↑", undefined],
    [DOWN, "Alt+↓", undefined],
    ["복제", "Shift+Alt+↓", undefined],
    ["삭제", "Ctrl+Shift+K", true],
  ]);
  expect(labels(items[0]?.items)).toEqual([
    "제목 1단계",
    "제목 2단계",
    "제목 3단계",
    "제목 4단계",
    "제목 5단계",
    "제목 6단계",
    "글머리표",
    "순서 있는 목록",
    "할 일",
    "인용",
    "안내",
    "코드",
  ]);
});

test.each([
  ["the first block", "하¦나⏎⏎둘⏎", [TYPES, DOWN, "복제", "삭제"]],
  ["the last block", "하나⏎⏎둘¦⏎", [TYPES, UP, "복제", "삭제"]],
  ["the only block", "하나¦⏎", [TYPES, "복제", "삭제"]],
  ["the first item", "- 가¦⏎- 나⏎", [TYPES, DOWN, "복제", "삭제"]],
  ["the last item", "- 가⏎- 나¦⏎", [TYPES, UP, DEEPER, "복제", "삭제"]],
  ["an item in an item", "- 가⏎  - 나¦⏎", [TYPES, BACK, "복제", "삭제"]],
  ["a task", "- [ ] 가¦⏎", [TYPES, "체크 전환", "복제", "삭제"]],
  ["a table", "| 가 |⏎|---|⏎| 1¦ |⏎", ["복제", "삭제"]],
])("what cannot be done is not in the menu of %s", (_, marked, want) => {
  expect(labels(menuOf(marked).items)).toEqual(want);
});

test("a heading or a callout is folded and unfolded in its menu, and the cursor in it goes to its end", () => {
  const { view, choose, read, items } = menuOf("## 제목⏎본¦문⏎⏎- 가⏎", "제목", blocks);
  expect(items.find(({ label }) => label === "접기")?.shortcut).toEqual(["Ctrl", "Shift", "["]);
  choose("접기");
  expect(read()).toBe("## 제목¦⏎본문⏎⏎- 가⏎");
  expect(hiddenFolds(view.state).map(({ from, to }) => [from, to])).toEqual([[5, 13]]);
  const again = blockItems(view, blockIn(view.state, "제목"));
  expect(labels(again)).not.toContain("접기");
  expect(again.find(({ label }) => label === "펴기")?.shortcut).toEqual(["Ctrl", "Shift", "]"]);
  again.find(({ label }) => label === "펴기")?.onSelect();
  expect(hiddenFolds(view.state)).toEqual([]);
  expect(labels(menuOf("> [!NOTE]- 가¦⏎> 글⏎", undefined, blocks).items)).toContain("펴기");
  // What has nothing to hide is not folded.
  expect(labels(menuOf("## 제¦목⏎⏎# 다음⏎", undefined, blocks).items)).not.toContain("접기");
  expect(labels(menuOf("- 가¦⏎  - 나⏎", undefined, blocks).items)).not.toContain("접기");
});

test("a kind the block has already is not offered", () => {
  const { items } = menuOf("## 제목¦⏎");
  expect(labels(items[0]?.items)).toEqual(expect.arrayContaining(["본문", "제목 1단계", "제목 3단계"]));
  expect(labels(items[0]?.items)).not.toContain("제목 2단계");
});

test.each<[string, string[], string, string]>([
  ["하¦나⏎⏎둘⏎⏎셋⏎", [UP], "둘", "둘⏎⏎하¦나⏎⏎셋⏎"],
  ["하나⏎⏎둘¦⏎⏎셋⏎", [DOWN], "둘", "하나⏎⏎셋⏎⏎둘¦⏎"],
  ["하나¦⏎⏎둘⏎", ["복제"], "둘", "하나¦⏎⏎둘⏎⏎둘⏎"],
  ["하나¦⏎⏎둘⏎", ["삭제"], "둘", "하나¦⏎"],
  ["하나¦⏎⏎둘⏎", [TYPES, "제목 2단계"], "둘", "하나¦⏎⏎## 둘⏎"],
  ["- 가¦⏎- 나⏎", [DEEPER], "나", "- 가¦⏎  - 나⏎"],
  ["- 가¦⏎  - 나⏎", [BACK], "나", "- 가¦⏎- 나⏎"],
  ["글¦⏎⏎- [ ] 할 일⏎", ["체크 전환"], "할 일", "글¦⏎⏎- [x] 할 일⏎"],
])("%s and %s", (marked, path, needle, want) => {
  const { choose, read, say } = menuOf(marked, needle);
  choose(...path);
  expect(read()).toBe(want);
  expect(say).not.toHaveBeenCalled();
});

test("a block that has another text by now is left alone, whatever is chosen", () => {
  const { view, items, read, say } = menuOf("- [ ] 가¦⏎- 나⏎", "가");
  view.dispatch({ changes: { from: 7, insert: "!" }, selection: { anchor: 0 } });
  const all = items.flatMap((item) => item.items ?? [item]);
  expect(all.length).toBeGreaterThan(6);
  for (const item of all) item.onSelect();
  expect(read()).toBe("¦- [ ] 가!⏎- 나⏎");
  expect(say.mock.calls).toEqual(all.map(() => [refusalText.changed, false]));
});

test("in a note that is only read by now nothing is done", () => {
  const { items, read, say } = menuOf("하나¦⏎⏎둘⏎", "둘", EditorState.readOnly.of(true));
  for (const item of items.flatMap((item) => item.items ?? [item])) item.onSelect();
  expect(read()).toBe("하나¦⏎⏎둘⏎");
  expect(say).not.toHaveBeenCalled();
});

test("while a syllable is open it says so, and the key that closed one is no reason to do nothing", () => {
  const { view, choose, read, say } = menuOf("하나¦⏎⏎둘⏎", "둘");
  const send = (event: Event) => view.contentDOM.dispatchEvent(event);
  send(new CompositionEvent("compositionstart", { bubbles: true }));
  choose(UP);
  expect(read()).toBe("하나¦⏎⏎둘⏎");
  expect(say.mock.calls).toEqual([[refusalText.composing, false]]);
  send(new KeyboardEvent("keydown", { key: "Process", code: "KeyD", isComposing: true, bubbles: true }));
  send(new CompositionEvent("compositionend", { bubbles: true }));
  choose(UP);
  expect(read()).toBe("둘⏎⏎하나¦⏎");
});

test("why a block cannot be moved is said when it is chosen", () => {
  const { items, choose, read, say } = menuOf("앞⏎⏎```⏎코드¦");
  expect(labels(items)).toEqual([UP, DOWN, "복제", "삭제"]);
  choose(UP);
  expect(read()).toBe(inLine(lines("앞⏎⏎```⏎코드¦")));
  expect(say.mock.calls).toEqual([[refusalText.openFence, true]]);
});

test("code copy checks the current fence, and is available on its own when locked", () => {
  const text = "  ~~~mermaid⏎  graph TD¦⏎    A-->B⏎  ~~~";
  const locked = menuOf(text, undefined, EditorState.readOnly.of(true));
  expect(labels(locked.items)).toEqual(["코드 복사"]);
  locked.choose("코드 복사");
  expect(locked.copy).toHaveBeenCalledWith("graph TD\n  A-->B");
  const { view, choose, say, copy } = menuOf(text);
  view.dispatch({ changes: { from: view.state.selection.main.head, insert: "!" } });
  choose("코드 복사");
  expect(copy).not.toHaveBeenCalled();
  expect(say).toHaveBeenCalledWith(refusalText.changed, false);
  expect(labels(menuOf("앞⏎⏎~~~devbox-db⏎{}¦⏎~~~⏎⏎뒤").items)).toEqual([UP, DOWN, "삭제"]);
});
