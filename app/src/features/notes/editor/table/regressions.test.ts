import { history, redo, undo, undoDepth } from "@codemirror/commands";
import { syntaxTree } from "@codemirror/language";
import { EditorState, StateEffect, Transaction } from "@codemirror/state";
import { EditorView, runScopeHandlers } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { codeColors } from "../../../../ui/code/theme";
import { watchComposition } from "../../../documents/composition";
import { documentExtensions } from "../../../documents/editorExtensions";
import { layerSlot, withLayer } from "../../../documents/editorLayer";
import { bringIn, fullText, outsideText, settled } from "../../../documents/outsideText";
import { noteLanguage } from "../../markdown/language";
import { editorPlace, keepPlace } from "../../viewPlace";
import { blockKeys } from "../blockKeys";
import { held, hold } from "../held";
import { editLayer } from "../index";
import { placed } from "../touch";
import { editTable } from "./grid";
import { cellStep, point } from "./history";
import { caretOf, enterTable, putCaret, tableKeys } from "./keys";
import { readTable } from "./read";

const language = await noteLanguage();
const note = "가 | 나\n--- | ---\n다 | 라";
let view: EditorView;
async function open(doc = note, row = 1, column = 0) {
  view = new EditorView({
    parent: document.body,
    state: EditorState.create({ doc, extensions: [history(), language, watchComposition, outsideText, editLayer] }),
  });
  view.dispatch(enterTable(0, { row, column }));
  await Promise.resolve();
}
afterEach(() => view?.destroy());
const current = () => document.activeElement as HTMLElement;
const text = () => view.state.doc.toString();
function input(value: string, at = value.length) {
  const box = current();
  box.textContent = value;
  putCaret(box, at);
  box.dispatchEvent(new InputEvent("input", { bubbles: true }));
}
const key = (name: string, options: KeyboardEventInit = {}) =>
  runScopeHandlers(view, new KeyboardEvent("keydown", { key: name, ...options }), "editor");

test.each(["delete", "move"])("an outside insertion keeps the block shortcut on the table: %s", async (action) => {
  await open();
  bringIn(view, "앞\n\n" + note);
  expect(view.state.field(held)?.from).toBe(3);
  expect(view.state.selection.main.head).toBe(3);
  if (action === "delete") key("K", { ctrlKey: true, shiftKey: true, keyCode: 75 });
  else key("ArrowUp", { altKey: true });
  expect(text()).toBe(action === "delete" ? "앞" : note + "\n\n앞");
  undo(view);
  await Promise.resolve();
  expect(text()).toBe("앞\n\n" + note);
  expect(current().ariaLabel).toBe("1행 1열");
});
test("block shortcuts refuse a disagreement between the cursor and the held block", async () => {
  await open();
  bringIn(view, "앞\n\n" + note);
  view.dispatch({ selection: { anchor: 0 }, effects: hold.of({ from: 3, at: 3 + note.indexOf("다") + 1 }) });
  key("K", { ctrlKey: true, shiftKey: true, keyCode: 75 });
  expect(text()).toBe("앞\n\n" + note);
});
test("the mapped composition stays the second 그 across two waiting rewrites", async () => {
  const before = "| 가 | 나 |\n|---|---|\n| 그린 | 라 |";
  await open(before);
  current().dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
  input("그린 그");
  const up = "윗글\n\n" + before.replace("그린", "그린 그");
  bringIn(view, up);
  bringIn(view, up.replace("그린 그", "그!") + "\n\n아래");
  input("그린 긍");
  const wanted = up.replace("그린 그", "긍!") + "\n\n아래";
  expect(fullText(view.state)).toBe(wanted);
  expect(settled(view.state).doc.toString()).toBe(wanted);
});
test.each(["undo", "redo"])("typing after %s targets the first unframed cell", async (way) => {
  await open();
  input("다x");
  view.dom.querySelector<HTMLElement>('[aria-label="1행 2열"]')!.focus();
  undo(view);
  await Promise.resolve();
  if (way === "redo") {
    view.dom.querySelector<HTMLElement>('[aria-label="머리글 2열"]')!.focus();
    redo(view);
    await Promise.resolve();
  }
  expect(current().ariaLabel).toBe("1행 1열");
  expect(caretOf(current())).toBe(way === "undo" ? 1 : 2);
  input(current().textContent + "z");
  expect(text()).toBe(note.replace("다 | 라", way === "undo" ? "| 다z | 라 |" : "| 다xz | 라 |"));
});

function typeZ() {
  const at = caretOf(current());
  const value = current().textContent!;
  input(value.slice(0, at) + "z" + value.slice(at), at + 1);
}

test.each(["range", "offscreen", "cursor"] as const)("a source %s survives a view change at a cell", async (kind) => {
  const doc = "before\n\n" + note;
  const at = doc.indexOf("다") + 1;
  const anchor = kind === "cursor" ? at : 1;
  const head = kind === "offscreen" ? anchor : at;
  const bare = EditorState.create({
    doc,
    selection: { anchor, head },
    extensions: [history(), language, watchComposition, outsideText, held, layerSlot.of(codeColors)],
  });
  view = new EditorView({ parent: document.body, state: bare });
  const place = kind === "offscreen" ? { pos: at, y: 0 } : editorPlace(view);
  view.setState(withLayer(view.state, editLayer));
  keepPlace(view, place);
  await Promise.resolve();
  if (kind === "cursor") {
    expect(view.state.field(held)?.at).toBe(at);
    return;
  }
  expect(view.state.field(held)).toBeNull();
  view.setState(withLayer(view.state, undefined));
  expect(view.state.selection.eq(bare.selection)).toBe(true);
});

test("the first paste after returning to a held cell stays in the table", async () => {
  const doc = "| A | B |\n|---|---|\n| C | D |";
  let stored = doc;
  const state = EditorState.create({
    doc,
    extensions: [
      documentExtensions(
        {
          edit(text) {
            stored = text;
          },
          save() {},
        },
        false,
        "글",
      ),
      held,
      language,
    ],
  });
  view = new EditorView({ parent: document.body, state: withLayer(state, editLayer) });
  view.dispatch(enterTable(0, { row: 0, column: 0, at: "end" }));
  await Promise.resolve();
  expect(current().ariaLabel).toBe("머리글 1열");
  const away = settled(withLayer(view.state, undefined));
  view.setState(EditorState.create({ doc: "other tab" }));
  view.setState(withLayer(away, editLayer));
  view.focus();
  await Promise.resolve();
  await Promise.resolve();
  expect(current().ariaLabel).toBe("머리글 1열");
  expect(caretOf(current())).toBe(1);
  expect(view.state.field(placed)).toBe(false);
  const paste = new Event("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(paste, "clipboardData", { value: { getData: () => "yz" } });
  current().dispatchEvent(paste);
  expect(stored).toBe(doc.replace("A", "Ayz"));
  expect(text()).toBe(stored);
  expect(undo(view)).toBe(true);
  await Promise.resolve();
  expect(stored).toBe(doc);
  expect(text()).toBe(doc);
  expect(current().ariaLabel).toBe("머리글 1열");
  expect(caretOf(current())).toBe(1);
});

test("a paste has its own history step between two keystrokes in the same cell", async () => {
  const time = vi.spyOn(Date, "now").mockReturnValue(10000);
  try {
    await open("| A | B |\n|---|---|\n| C | D |", 0, 0);
    input("Ax");
    time.mockReturnValue(10010);
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: { getData: () => "yz" } });
    current().dispatchEvent(paste);
    expect(text()).toContain("| Axyz | B |");
    expect(undoDepth(view.state)).toBe(2);
    time.mockReturnValue(10020);
    input("Axyze");
    for (const [run, value] of [
      [undo, "Axyz"],
      [undo, "Ax"],
      [redo, "Axyz"],
      [redo, "Axyze"],
    ] as const) {
      expect(run(view)).toBe(true);
      await Promise.resolve();
      expect(text()).toContain(`| ${value} | B |`);
      expect(current().ariaLabel).toBe("머리글 1열");
      expect(caretOf(current())).toBe(value.length);
    }
  } finally {
    time.mockRestore();
  }
});

test.each(["undo", "redo"])("typing after %s follows changes inside the table and the cell", async (way) => {
  const original = "| 가 | 나 |\n|---|---|\n| 다 | 라 |";
  await open(original, 1, 1);
  input("라x");
  const outside = (from: number, insert: string) =>
    view.dispatch({ changes: { from, insert }, annotations: Transaction.addToHistory.of(false) });
  outside(text().indexOf("| 다"), "| 새 | 행 |\n");
  outside(text().indexOf("라"), "앞");
  const added = [" 열 |", "---|", " a |", " b |"];
  view.dispatch({
    changes: added.map((insert, i) => ({ from: view.state.doc.line(i + 1).from + 1, insert })),
    annotations: Transaction.addToHistory.of(false),
  });
  undo(view);
  await Promise.resolve();
  if (way === "redo") {
    outside(text().indexOf("앞"), "더");
    redo(view);
    await Promise.resolve();
  }
  expect(current().ariaLabel).toBe("2행 3열");
  const expected = way === "redo" ? "더앞라x" : "앞라";
  expect(caretOf(current())).toBe(expected.length);
  typeZ();
  expect(text()).toBe("| 열 | 가 | 나 |\n|---|---|---|\n| a | 새 | 행 |\n| b | 다 | " + expected + "z |");
});

test.each(["delete", "move", "duplicate"])("block %s history restores a missing third cell", async (action) => {
  const header = "| 가 | 나 | 다 |\n|---|---|---|\n";
  const row = action === "move" ? "| 1" : "| 1 |";
  const table = header + row;
  const note = table + "\n\n아래";
  await open(note, 1, 2);
  expect(current().ariaLabel).toBe("1행 3열");
  if (action === "delete") key("K", { ctrlKey: true, shiftKey: true, keyCode: 75 });
  else key("ArrowDown", { altKey: true, shiftKey: action === "duplicate" });
  await Promise.resolve();
  expect(text()).not.toBe(note);
  undo(view);
  await Promise.resolve();
  expect(text()).toBe(note);
  expect(current().ariaLabel).toBe("1행 3열");
  if (action !== "delete") {
    redo(view);
    await Promise.resolve();
    expect(current().ariaLabel).toBe("1행 3열");
  }
  typeZ();
  const edited = header + "| 1 |  | z |";
  expect(text()).toBe(
    action === "move" ? "아래\n\n" + edited : (action === "duplicate" ? table + "\n\n" : "") + edited + "\n\n아래",
  );
});

test.each(["column", "row", "moveRow", "moveColumn"] as const)(
  "history resolves a changed %s before typing",
  async (what) => {
    const header = "| 가 | 나 | 다 |\n|---|---|---|\n";
    // Identical surviving text does not mean a removed cell or row was moved.
    const first = what === "column" || what === "moveColumn" ? "| 3 | 2 | 3 |" : "| 1 | 2 | 3 |";
    const second = what === "row" ? first : "| 4 | 5 | 6 |";
    await open(header + first + "\n" + second, 1, 2);
    key("ArrowDown", { altKey: true, shiftKey: true });
    await Promise.resolve();
    const from = header.length;
    const end = from + first.length;
    const changes =
      what === "row"
        ? [{ from, to: end + 1 }]
        : what === "moveRow"
          ? [
              { from, to: end + 1 },
              { from: end + second.length + 1, insert: "\n" + first },
            ]
          : what === "moveColumn"
            ? [
                { from: from + 5, insert: " 3 |" },
                { from: end - 4, to: end },
              ]
            : [{ from: end - 4, to: end }];
    view.dispatch({ changes, annotations: Transaction.addToHistory.of(false) });
    undo(view);
    await Promise.resolve();
    const name = { row: "머리글 1열", column: "1행 2열", moveRow: "2행 3열", moveColumn: "1행 2열" }[what];
    expect(current().ariaLabel).toBe(name);
    typeZ();
    expect(current().textContent).toContain("z");
    expect(text()).toContain({ row: "가z", column: "2z", moveRow: "3z", moveColumn: "3z" }[what]);
  },
);

test("grouped typing keeps the last caret on redo after another row is added", async () => {
  await open();
  input("다x");
  input("다xy");
  const from = text().indexOf("| 다");
  view.dispatch({ changes: { from, insert: "새 | 행\n" }, annotations: Transaction.addToHistory.of(false) });
  undo(view);
  await Promise.resolve();
  expect(text()).toContain("새 | 행\n다 | 라");
  redo(view);
  await Promise.resolve();
  expect(current().ariaLabel).toBe("2행 1열");
  typeZ();
  expect(text()).toContain("새 | 행\n| 다xyz | 라 |");
});

test("column history retains the row and caret after remapping", async () => {
  await open(note + "\n마 | 바");
  editTable(view, "columnRight");
  await Promise.resolve();
  view.dispatch({ changes: { from: 0, insert: "앞\n\n" }, annotations: Transaction.addToHistory.of(false) });
  undo(view);
  await Promise.resolve();
  expect(current().ariaLabel).toBe("1행 1열");
  expect(view.state.selection.main.head).toBe(3);
  redo(view);
  await Promise.resolve();
  expect(current().ariaLabel).toBe("1행 2열");
  expect(caretOf(current())).toBe(0);
});
test("composition does not replace the text node with a tab or full-width space in it", async () => {
  await open(note.replace("다", "　a\tb\u00a0"));
  const box = current();
  const node = box.firstChild as Text;
  box.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
  node.appendData("한");
  putCaret(box, node.length);
  box.dispatchEvent(new InputEvent("input", { bubbles: true }));
  expect(box.firstChild).toBe(node);
  expect(text()).toContain("　a\tb\u00a0한");
});
test("native caret changes survive two programmatic refocuses", async () => {
  await open(note.replace("다", "a\\|b"));
  putCaret(current(), 2);
  document.dispatchEvent(new Event("selectionchange"));
  await Promise.resolve();
  const at = text().indexOf("b");
  expect(view.state.field(held)?.at).toBe(at);
  for (let i = 0; i < 2; i++) {
    view.focus();
    await Promise.resolve();
    await Promise.resolve();
    expect(caretOf(current())).toBe(2);
    expect(view.state.field(held)?.at).toBe(at);
  }
});
test("only the held table has a tab stop while locked", async () => {
  await open(note + "\n\n" + note);
  view.dom.querySelectorAll<HTMLElement>('[aria-label="1행 1열"]')[1]!.focus();
  const boxes = view.dom.querySelectorAll("table [tabindex='0']");
  expect(boxes).toHaveLength(0);
  view.dispatch({ effects: StateEffect.appendConfig.of(EditorState.readOnly.of(true)) });
  expect(view.dom.querySelectorAll("table [tabindex='0']")).toHaveLength(1);
  view.dispatch({ selection: { anchor: note.length + 1 } });
  expect(view.dom.querySelectorAll("table [tabindex='0']")).toHaveLength(0);
});

test("a row restored ahead of the background parser keeps its cell and caret", () => {
  const prefix = "위\n\n".repeat(400);
  const from = prefix.length;
  const text = "| 가 | 나 |\n| --- | --- |\n| 다 | 라 |\n| 마 | 바 |";
  const at = from + text.indexOf("라") + 1;
  const table = readTable(text);
  if (typeof table === "string") throw Error(table);
  const place = point(table, { from, at }, 1);
  let state = EditorState.create({
    doc: prefix + text,
    selection: { anchor: from },
    extensions: [language, history(), held],
  });
  state = state.update({
    changes: { from: from + text.indexOf("\n| 다"), to: from + text.indexOf("\n| 마") },
    effects: [cellStep(place, place), hold.of({ from, at })],
  }).state;
  let clock = 0;
  const now = vi.spyOn(Date, "now").mockImplementation(() => (clock += 30));
  try {
    state = state.update({ changes: { from: 0, insert: "앞" }, annotations: Transaction.addToHistory.of(false) }).state;
    undo({
      state,
      dispatch: (tr) => {
        state = tr.state;
      },
    });
    expect(syntaxTree(state).length).toBeLessThan(from);
    expect(state.field(held)).toEqual({ from: from + 1, at: at + 1 });
  } finally {
    now.mockRestore();
  }
});
test("table keys precede block commands", () => {
  const layer = editLayer as readonly unknown[];
  expect(layer.indexOf(tableKeys)).toBeLessThan(layer.indexOf(blockKeys));
});
test("a lost menu key release cannot leave a context menu handler behind", async () => {
  await open();
  current().dispatchEvent(new KeyboardEvent("keydown", { key: "ContextMenu", bubbles: true, cancelable: true }));
  const menu = () => document.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
  expect(menu()).toBe(false);
  window.dispatchEvent(new Event("blur"));
  expect(menu()).toBe(true);
});
