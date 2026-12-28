import { history, redo, undo } from "@codemirror/commands";
import { forceParsing } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import { noteLanguage } from "../../markdown/language";
import { blocks } from "../blocks";
import { guard } from "../guard";
import { held, hold } from "../held";
import { look } from "../look";
import { enterTable, tableKeys } from "./keys";
import * as reader from "./read";

const language = await noteLanguage();
const table = "| 가 | 나 |\n| - | - |\n| 다 | 라 |";
function make(doc: string) {
  const state = EditorState.create({ doc, extensions: [guard, language, history(), tableKeys, blocks] });
  return new EditorView({ state, parent: document.body });
}
test("the held position follows an input and edits ahead, undo and redo", async () => {
  const view = make("위\n\n" + table);
  try {
    const box = view.dom.querySelector<HTMLElement>('[aria-label="1행 2열"]')!;
    view.dispatch(enterTable(3, { row: 1, column: 1 }));
    await Promise.resolve();
    expect(document.activeElement).toBe(box);
    box.textContent = "라|한 ";
    document.getSelection()?.collapse(box.firstChild, 4);
    box.dispatchEvent(new InputEvent("input", { bubbles: true }));
    const text = "위\n\n" + table.replace("라", "라\\|한");
    expect(view.state.doc.toString()).toBe(text);
    expect(view.state.field(held)).toEqual({ from: 3, at: text.indexOf("한") + 1 });
    expect(view.state.selection.main.head).toBe(3);
    undo(view);
    await Promise.resolve();
    expect(view.state.doc.toString()).toBe("위\n\n" + table);
    expect(document.activeElement).toBe(box);
    redo(view);
    await Promise.resolve();
    expect(view.state.doc.toString()).toBe(text);
    view.dispatch({ changes: { from: 3, insert: "글\n\n" } });
    await Promise.resolve();
    expect(box.isConnected).toBe(true);
    expect(view.state.selection.main.head).toBe(6);
    expect(view.state.field(held)).toEqual({ from: 6, at: text.indexOf("한") + 4 });
    view.dispatch({ changes: { from: text.indexOf("| 다") + 3, insert: "| 새 | 행 |\n" } });
    await Promise.resolve();
    expect(document.activeElement?.ariaLabel).toBe("2행 2열");
  } finally {
    view.destroy();
  }
});
test("a different drawn block cannot keep a vanished cell's focus", async () => {
  const view = make(table);
  try {
    view.dispatch(enterTable(0, { row: 1, column: 1 }));
    await Promise.resolve();
    view.dispatch({ changes: { from: 0, to: table.length, insert: "![그림](a.png)" } });
    await Promise.resolve();
    expect(view.state.field(held)).toBeNull();
    expect(view.state.selection.main.head).toBe(view.state.doc.length);
  } finally {
    view.destroy();
  }
});
test.each(["- 위", "> 위"])("a table attached to %s stays source even at its cursor", (prefix) => {
  const view = make(prefix + "\n" + table);
  try {
    expect(forceParsing(view, view.state.doc.length, 5000)).toBe(true);
    expect(view.dom.querySelector("table")).toBeNull();
    view.dispatch({ selection: { anchor: prefix.length + 3 } });
    expect(view.dom.querySelector(".cm-note-reason")?.textContent).toContain("윗글");
  } finally {
    view.destroy();
  }
});
test("native cell input reuses the table read for history and leaves neighbouring tables alone", async () => {
  const middle = "| A | B |\n| - | - |\n| 0 | 0 |\n| 0 | 끝 |\n";
  const from = table.length + 2;
  const doc = table + "\n\n" + middle + "\n" + table;
  const view = make(doc);
  try {
    forceParsing(view, doc.length, 5000);
    view.dispatch(enterTable(from, { row: 1, column: 1 }));
    await Promise.resolve();
    const box = document.activeElement as HTMLElement;
    const tables = [...view.dom.querySelectorAll("table")];
    expect(tables).toHaveLength(3);
    const parse = vi.spyOn(reader, "readTable");
    box.textContent = "0한";
    document.getSelection()?.collapse(box.firstChild, 2);
    box.dispatchEvent(new InputEvent("input", { bubbles: true }));
    const at = from + middle.indexOf("0 | 0") + "0 | 0".length;
    expect(view.state.doc.toString()).toBe(doc.slice(0, at) + "한" + doc.slice(at));
    expect(parse.mock.calls.filter(([text]) => text.length >= middle.length)).toHaveLength(1);
    expect(document.activeElement).toBe(box);
    for (const table of tables) expect(table.isConnected).toBe(true);
  } finally {
    vi.restoreAllMocks();
    view.destroy();
  }
});
test("only the focused cell asks for its own paint layer as focus moves", () => {
  const view = new EditorView({ doc: table, extensions: [language, tableKeys, blocks, look], parent: document.body });
  try {
    forceParsing(view, table.length, 5000);
    const cells = [...view.dom.querySelectorAll<HTMLElement>('.cm-note-grid [role="textbox"]')];
    expect(cells).toHaveLength(4);
    const separate = () => cells.filter((box) => getComputedStyle(box).transform === "translateZ(0)");
    expect(separate()).toHaveLength(0);
    for (const box of cells) {
      box.focus();
      expect(separate()).toEqual([box]);
    }
  } finally {
    view.destroy();
  }
});
test("one letter in a table of 200 rows by 10 columns only redraws its own row", async () => {
  const row = "| 1 ".repeat(10) + "|";
  const doc = row + "\n" + "| - ".repeat(10) + "|" + ("\n" + row).repeat(200);
  const state = EditorState.create({ doc, extensions: [guard, await noteLanguage(), tableKeys, blocks] });
  const view = new EditorView({ state, parent: document.body });
  try {
    const table = view.dom.querySelector("table")!;
    expect(table.rows).toHaveLength(201);
    const spy = vi.spyOn(HTMLTableRowElement.prototype, "cells", "get");
    const at = doc.indexOf("1", doc.length / 2);
    view.dispatch({
      changes: { from: at, insert: "x" },
      effects: hold.of({ from: 0, at: at + 1 }),
      userEvent: "input.type",
    });
    expect(new Set(spy.mock.contexts).size).toBe(1);
    expect(table.textContent).toContain("x1");
  } finally {
    vi.restoreAllMocks();
    view.destroy();
  }
});
