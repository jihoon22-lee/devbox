import { history, undo } from "@codemirror/commands";
import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { noteLanguage } from "../markdown/language";
import { held, hold, holding } from "./held";
import { cellAt, readTable } from "./table/read";

const text = "가 | 나\n-- | --\n다 | 라";
const language = await noteLanguage();
test("hold follows both places, including a new outer pipe, until a selection", () => {
  const state = EditorState.create({ doc: text, extensions: [holding, language] });
  const there = state.update({ selection: { anchor: 0 }, effects: hold.of({ from: 0, at: 1 }) }).state;
  const moved = there.update({ changes: { from: 0, insert: "앞\n\n| " } }).state;
  expect(moved.field(held)).toEqual({ from: 3, at: 6 });
  expect(moved.update({ selection: { anchor: 3 } }).state.field(held)).toBeNull();
});
test("undo with the selection at the first character goes to the changed cell", () => {
  let state = EditorState.create({ doc: text, extensions: [holding, language, history()] });
  state = state.update({
    changes: { from: text.length, insert: "끝" },
    effects: hold.of({ from: 0, at: text.length + 1 }),
  }).state;
  undo({
    state,
    dispatch: (tr) => {
      state = tr.state;
    },
  });
  expect(state.field(held)).toEqual({ from: 0, at: text.length });
});
test("cellAt counts displayed characters and finds the nearest remaining row", () => {
  const table = readTable(text + "\\|끝");
  if (typeof table === "string") throw Error(table);
  expect(cellAt(table, text.length + 2)).toEqual({ row: 1, column: 1, caret: 2 });
  expect(cellAt(table, text.length + 10)).toMatchObject({ row: 1, column: null });
});
