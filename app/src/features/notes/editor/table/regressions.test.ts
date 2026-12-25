import { history, redo, undo } from "@codemirror/commands";
import { syntaxTree } from "@codemirror/language";
import { EditorState, StateEffect, Transaction } from "@codemirror/state";
import { EditorView, runScopeHandlers } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { watchComposition } from "../../../documents/composition";
import { bringIn, fullText, outsideText, settled } from "../../../documents/outsideText";
import { noteLanguage } from "../../markdown/language";
import { blockKeys } from "../blockKeys";
import { held, hold } from "../held";
import { editLayer } from "../index";
import { editTable } from "./grid";
import { cellStep } from "./history";
import { caretOf, enterTable, putCaret, tableKeys } from "./keys";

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
  const point = { from, row: 1, column: 1, caret: 1 };
  let state = EditorState.create({
    doc: prefix + text,
    selection: { anchor: from },
    extensions: [language, history(), held],
  });
  state = state.update({
    changes: { from: from + text.indexOf("\n| 다"), to: from + text.indexOf("\n| 마") },
    effects: [cellStep(point, point), hold.of({ from, at })],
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
