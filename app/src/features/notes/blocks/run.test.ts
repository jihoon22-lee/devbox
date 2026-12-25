import { defaultKeymap, history } from "@codemirror/commands";
import { forceParsing } from "@codemirror/language";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { watchComposition } from "../../documents/composition";
import { createSlot } from "../database/slot";
import { blockKeys } from "../editor/blockKeys";
import { blocks, hiddenFolds } from "../editor/blocks";
import { foldAt, folding } from "../editor/folds";
import { noteHost } from "../editor/guard";
import { noteLanguage } from "../markdown/language";
import { duplicate, move, moveTo, remove } from "./move";
import { refusalText } from "./plan";
import { runBlock, type SeenBlock } from "./run";
import { lines } from "./test-notes";
import { siblings, type Unit } from "./unit";

const language = await noteLanguage();
const views: EditorView[] = [];
afterEach(() => {
  for (const view of views.splice(0)) view.destroy();
});

/** An editor with the note and its cursor at `¦`, or with what is between two of them selected. */
function mount(marked: string, more: Extension = [], first: Extension = language) {
  const [before = "", inside = "", after] = lines(marked).split("¦");
  const say = vi.fn();
  const sent = vi.fn();
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc: before + inside + (after ?? ""),
      selection: { anchor: before.length, head: before.length + (after === undefined ? 0 : inside.length) },
      extensions: [
        first,
        history(),
        watchComposition,
        blockKeys,
        keymap.of(defaultKeymap),
        noteHost.of({
          database: createSlot(),
          newDatabase() {},
          source() {},
          render: async () => document.createDocumentFragment(),
          copy() {},
          docId: () => "note",
          leave() {},
          follow() {},
          say,
          menu() {},
        }),
        EditorView.updateListener.of(({ docChanged, selectionSet }) => {
          if (docChanged || selectionSet) sent();
        }),
        more,
      ],
    }),
  });
  views.push(view);
  // Publish the completed tree to the view before foldAt reads it.
  forceParsing(view, view.state.doc.length, 5000);
  const read = () => {
    const { doc, selection } = view.state;
    const { from, to, empty } = selection.main;
    const text = `${doc.sliceString(0, from)}¦${empty ? "" : `${doc.sliceString(from, to)}¦`}${doc.sliceString(to)}`;
    return text.replaceAll("\n", "⏎");
  };
  return { view, say, sent, read };
}

const codes = { ArrowUp: 38, ArrowDown: 40, Enter: 13, Backspace: 8, Tab: 9, K: 75, "]": 221, "[": 219 };
const places: Record<string, string> = { K: "KeyK", "]": "BracketRight", "[": "BracketLeft" };
/** Presses `Alt-ArrowUp` and the like. Whether the editor kept the key for itself. */
function press(view: EditorView, name: string): boolean {
  const parts = name.split("-");
  const key = parts.at(-1) as keyof typeof codes;
  const event = new KeyboardEvent("keydown", {
    key,
    code: places[key] ?? key,
    keyCode: codes[key],
    altKey: parts.includes("Alt"),
    shiftKey: parts.includes("Shift"),
    ctrlKey: parts.includes("Ctrl"),
    bubbles: true,
    cancelable: true,
  });
  view.contentDOM.dispatchEvent(event);
  return event.defaultPrevented;
}
const blockKeyNames = ["Alt-ArrowUp", "Alt-ArrowDown", "Shift-Alt-ArrowUp", "Shift-Alt-ArrowDown", "Ctrl-Shift-K"];
const down = (state: EditorState, unit: Unit) => move(state, unit, 1);

test.each([
  ["Alt-ArrowUp", "둘¦⏎⏎하나⏎"],
  ["Alt-ArrowDown", "하나⏎⏎둘¦⏎"],
  ["Shift-Alt-ArrowDown", "하나⏎⏎둘⏎⏎¦둘⏎"],
  ["Shift-Alt-ArrowUp", "하나⏎⏎둘¦⏎⏎둘⏎"],
  ["Ctrl-Shift-K", "하나¦⏎"],
])("%s", (key, want) => {
  const { view, say, read } = mount("하나⏎⏎둘¦⏎");
  expect(press(view, key)).toBe(true);
  expect(read()).toBe(want);
  expect(say).not.toHaveBeenCalled();
});

test.each([
  ["a note that is only read", "하나⏎⏎둘¦⏎⏎셋", EditorState.readOnly.of(true)],
  ["a blank line", "하나⏎¦⏎둘⏎", []],
])("in %s the keys do nothing, and no other command does", (_, marked, more) => {
  const { view, say, sent, read } = mount(marked, more);
  for (const key of blockKeyNames) expect(press(view, key), key).toBe(true);
  expect(read()).toBe(marked);
  expect(sent).not.toHaveBeenCalled();
  expect(say).not.toHaveBeenCalled();
});

test("nothing is done while a syllable is composed, and with the key that ended it", () => {
  const { view, say, sent } = mount("하나⏎⏎둘¦⏎");
  const composition = (type: string) =>
    view.contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true, data: "" }));
  composition("compositionstart");
  expect(runBlock(view, remove)).toBe(true);
  const key = { bubbles: true, cancelable: true, key: "Process", code: "ArrowUp", keyCode: 229 };
  view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { ...key, isComposing: true }));
  composition("compositionend");
  expect(runBlock(view, remove)).toBe(true);
  expect(sent).not.toHaveBeenCalled();
  expect(say).not.toHaveBeenCalled();
  view.contentDOM.dispatchEvent(new KeyboardEvent("keyup", key));
  expect(runBlock(view, remove)).toBe(true);
  expect(sent).toHaveBeenCalledTimes(1);
});

test("why nothing is done is said, with the way to the source when it helps there", () => {
  const said = (marked: string, key: string) => {
    const { view, say, sent } = mount(marked);
    expect(press(view, key)).toBe(true);
    expect(sent).not.toHaveBeenCalled();
    return say.mock.calls;
  };
  expect(said("하¦나⏎⏎둘¦⏎", "Ctrl-Shift-K")).toEqual([[refusalText.many, true]]);
  expect(said("앞⏎⏎```⏎코¦드", "Alt-ArrowUp")).toEqual([[refusalText.openFence, true]]);
  expect(said("- - 가⏎  - ¦나", "Alt-ArrowUp")).toEqual([[refusalText.sameLine, true]]);
  expect(said("    코¦드", "Shift-Alt-ArrowDown")).toEqual([[refusalText.differs, true]]);
  expect(said("---⏎a¦: 1⏎---⏎글", "Alt-ArrowDown")).toEqual([[refusalText.front, false]]);
  expect(said("```devbox-db⏎¦a⏎```", "Shift-Alt-ArrowDown")).toEqual([[refusalText.database, false]]);
  expect(said("¦하나⏎⏎둘", "Alt-ArrowUp")).toEqual([]);
});

test("a note that is still read is not changed", () => {
  const { view, say, sent } = mount("하나⏎⏎둘¦", [], []);
  expect(press(view, "Alt-ArrowUp")).toBe(true);
  expect(say.mock.calls).toEqual([[refusalText.unread, false]]);
  expect(sent).not.toHaveBeenCalled();
});

test.each([
  ["three clicks select the line break too", "¦하나⏎¦⏎둘⏎", "둘⏎⏎¦하나¦⏎"],
  ["the blank lines around a block do not count", "하나⏎¦⏎둘⏎⏎¦셋⏎", ""],
  ["all of a block", "¦하나⏎이어서¦⏎⏎둘⏎", "둘⏎⏎¦하나⏎이어서¦⏎"],
  ["an item and one under it", "- 하¦나⏎  - 안¦쪽⏎- 둘⏎", "- 둘⏎- 하¦나⏎  - 안¦쪽⏎"],
])("one block is selected: %s", (_, marked, want) => {
  const { view, say, read } = mount(marked);
  press(view, "Alt-ArrowDown");
  expect(say).not.toHaveBeenCalled();
  if (want) expect(read()).toBe(want);
  else expect(view.state.doc.toString()).toBe("하나\n\n셋\n\n둘\n");
});

test("two items of one list are two blocks", () => {
  const { view, say, sent } = mount("- 하¦나⏎- 둘¦⏎- 셋⏎");
  press(view, "Alt-ArrowDown");
  expect(say.mock.calls).toEqual([[refusalText.many, true]]);
  expect(sent).not.toHaveBeenCalled();
});

test("a block that is not the one that was seen is left alone", () => {
  const seen: SeenBlock = { docId: "note", from: 4, text: "둘" };
  const cases: SeenBlock[] = [
    { ...seen, docId: "other" },
    { ...seen, text: "둘 " },
    { ...seen, from: 3 },
    { ...seen, from: 400 },
  ];
  for (const other of cases) {
    const { view, say, sent } = mount("하¦나⏎⏎둘⏎⏎셋⏎");
    expect(runBlock(view, down, other)).toBe(true);
    expect(sent).not.toHaveBeenCalled();
    expect(say.mock.calls).toEqual([[refusalText.changed, false]]);
  }
});

test.each<[string, string, (state: EditorState, unit: Unit) => ReturnType<typeof move>, string]>([
  ["the cursor elsewhere stays", "하¦나⏎⏎둘⏎⏎셋⏎", down, "하¦나⏎⏎셋⏎⏎둘⏎"],
  ["also in the one it changes places with", "하나⏎⏎둘⏎⏎¦셋⏎", down, "하나⏎⏎¦셋⏎⏎둘⏎"],
  ["and at the end of that one", "하나⏎⏎둘⏎⏎셋¦⏎", down, "하나⏎⏎셋¦⏎⏎둘⏎"],
  ["in the block it goes along", "하나⏎⏎둘¦⏎⏎셋⏎", down, "하나⏎⏎셋⏎⏎둘¦⏎"],
  ["a copy does not take it", "하나⏎⏎둘¦⏎⏎셋⏎", duplicate, "하나⏎⏎둘¦⏎⏎둘⏎⏎셋⏎"],
  ["nor does what is behind a deleted block", "하¦나⏎⏎둘⏎⏎셋⏎", remove, "하¦나⏎⏎셋⏎"],
])("a command of a handle: %s", (_, marked, command, want) => {
  const { view, read } = mount(marked);
  runBlock(view, command, { docId: "note", from: 4, text: "둘" });
  expect(read()).toBe(want);
});

const up = (state: EditorState, unit: Unit) => move(state, unit, -1);
/** In front of the heading `# 나`. */
const below = (state: EditorState, unit: Unit) =>
  moveTo(state, unit, siblings(state, unit).find(({ from }) => state.doc.lineAt(from).text === "# 나") ?? null);
const FOLDED = "글⏎⏎# 가⏎하나⏎⏎둘⏎⏎# 나⏎셋⏎⏎넷¦⏎";
/** The lines whose text is hidden. */
const closed = (state: EditorState) => hiddenFolds(state).map(({ at }) => state.doc.lineAt(at).text);
test.each<[string, string, typeof up, string, string[]]>([
  ["글", "a text that would be hidden there shows it", below, "# 가⏎하나⏎⏎둘⏎⏎글⏎⏎# 나⏎셋⏎⏎넷¦⏎", []],
  ["# 가", "the folded line alone goes, unfolded", down, "글⏎⏎하나⏎# 가⏎⏎둘⏎⏎# 나⏎셋⏎⏎넷¦⏎", []],
  // A heading ends what is hidden, and is seen.
  ["# 나", "a heading goes up into it", up, "글⏎⏎# 가⏎하나⏎⏎# 나⏎⏎둘⏎⏎셋⏎⏎넷¦⏎", ["# 가"]],
  ["글", "a text above it goes away", remove, "# 가⏎하나⏎⏎둘⏎⏎# 나⏎셋⏎⏎넷¦⏎", ["# 가"]],
])("beside a folded heading, %s: %s", (text, _, command, want, stays) => {
  const { view, read } = mount(FOLDED, blocks);
  view.dispatch(folding(view.state, foldAt(view.state, 3) ?? expect.fail("no fold"), true));
  expect(closed(view.state)).toEqual(["# 가"]);
  runBlock(view, command, { docId: "note", from: lines(FOLDED).indexOf(text), text });
  expect(read()).toBe(want);
  expect(closed(view.state)).toEqual(stays);
});

const levelKeys = ["Tab", "Shift-Tab", "Ctrl-]", "Ctrl-["];

test.each([
  ["Tab", "- 가⏎  - 나⏎    - ¦다⏎  - 라⏎", "- 가⏎  - 나⏎    - ¦다⏎  - 라⏎"],
  ["Tab", "- 가⏎  - 나⏎  - ¦다⏎", "- 가⏎  - 나⏎    - ¦다⏎"],
  ["Ctrl-]", "- 가⏎  - 나⏎  - ¦다⏎", "- 가⏎  - 나⏎    - ¦다⏎"],
  ["Shift-Tab", "- 가⏎  - 나⏎  - ¦다⏎", "- 가⏎  - 나⏎- ¦다⏎"],
  ["Ctrl-[", "- 가⏎  - 나⏎  - ¦다⏎", "- 가⏎  - 나⏎- ¦다⏎"],
])("%s on a list item: %s", (key, marked, want) => {
  const { view, say, read } = mount(marked);
  expect(press(view, key)).toBe(true);
  expect(read()).toBe(want);
  expect(say).not.toHaveBeenCalled();
});

test("on many items or in a note that is only read the keys for the level do nothing", () => {
  const read = mount("- 가⏎- ¦나⏎", EditorState.readOnly.of(true));
  const many = mount("- 가⏎- 하¦나⏎- 둘¦⏎");
  for (const key of levelKeys) {
    expect(press(read.view, key), key).toBe(true);
    expect(press(many.view, key), key).toBe(true);
  }
  expect(read.sent).not.toHaveBeenCalled();
  expect(read.say).not.toHaveBeenCalled();
  expect(many.sent).not.toHaveBeenCalled();
  expect(many.say.mock.calls).toEqual(levelKeys.map(() => [refusalText.many, true]));
  // The blank lines at both ends are no items, and those between them are.
  const wide = mount("글⏎¦⏎- 가⏎- 나⏎⏎¦⏎끝⏎");
  for (const key of levelKeys) expect(press(wide.view, key), key).toBe(true);
  expect(wide.sent).not.toHaveBeenCalled();
  expect(wide.say.mock.calls).toEqual(levelKeys.map(() => [refusalText.many, true]));
});

test.each([
  ["text", "하¦나⏎"],
  ["a blank line", "- 가⏎¦⏎글⏎"],
  ["a list in a quote", "> - 가⏎> - ¦나⏎"],
  ["the code in an item", "- 가⏎- 나⏎  ```⏎  코¦드⏎  ```⏎"],
])("in %s the keys for the level are those of the source view", (_, marked) => {
  const { view, say, read, sent } = mount(marked);
  // Without a command the browser moves the focus.
  expect(press(view, "Tab")).toBe(false);
  expect(press(view, "Shift-Tab")).toBe(false);
  expect(sent).not.toHaveBeenCalled();
  expect(press(view, "Ctrl-]")).toBe(true);
  const { number } = view.state.doc.lineAt(view.state.selection.main.head);
  expect(read().split("⏎")[number - 1]).toBe(`  ${marked.split("⏎")[number - 1]}`);
  expect(press(view, "Ctrl-[")).toBe(true);
  expect(read()).toBe(marked);
  expect(say).not.toHaveBeenCalled();
});

test.each([
  ["- [ ] 할¦ 일⏎", "- [x] 할¦ 일⏎"],
  ["¦- [x] 할 일⏎", "¦- [ ] 할 일⏎"],
  ["> 1. [ ] 할 일¦⏎", "> 1. [x] 할 일¦⏎"],
  ["- [ ] ¦", "- [x] ¦"],
  ["- [ ] 할 일⏎  - 하¦위⏎", ""],
  ["글¦⏎", ""],
])("Ctrl+Enter ticks a task and is left as it was elsewhere: %s", (marked, want) => {
  const { view, read } = mount(marked);
  expect(press(view, "Ctrl-Enter")).toBe(true);
  if (want) expect(read()).toBe(want);
  // CodeMirror's own command puts in a line.
  else expect(view.state.doc.lines).toBe(lines(marked).split("\n").length + 1);
});

test.each([
  ["---⏎a: 1⏎---⏎¦글⏎", "Backspace", true],
  ["---⏎a: 1⏎---⏎¦글⏎", "Shift-Backspace", true],
  ["---⏎a: 1⏎---⏎글¦⏎", "Backspace", false],
  ["---⏎a: 1⏎---⏎¦⏎글⏎", "Backspace", false],
  ["---⏎a: 1⏎---¦", "Backspace", false],
  ["¦글", "Backspace", false],
])("Backspace does not reach the end of the front matter: %s with %s", (marked, key, kept) => {
  const { view, read } = mount(marked);
  press(view, key);
  if (kept) expect(read()).toBe(marked);
  else expect(view.state.doc.length).toBe(lines(marked).length - (marked.startsWith("¦") ? 1 : 2));
});
