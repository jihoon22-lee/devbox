import { history, undo } from "@codemirror/commands";
import { Compartment, EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { noteLanguage } from "../markdown/language";
import { drawnAt } from "./blocks";
import { maybeRow, otherProperties, rowNote, setRowNote } from "./drawn/properties";
import { editLayer } from "./index";

const language = await noteLanguage();
const front = "---\ndevbox-row: ops/a\nstate: a\ntags: 운영\nmemo: 다음\n---";
const prefix = front + "\n";
const body = "본문";
const at = prefix.length;
const layer = new Compartment();
function make(doc = prefix + body) {
  const state = EditorState.create({ doc, extensions: [language, history(), rowNote, layer.of(editLayer)] });
  return state.update({ effects: setRowNote.of(true) }).state;
}
test("the marker only decides to ask and the other properties exclude row values", () => {
  expect(maybeRow(front)).toBe(true);
  expect(maybeRow("---\nmemo: devbox-row: ops/a\n---")).toBe(false);
  expect(otherProperties(front, new Set(["devbox-row", "state"]))).toBe("tags 운영 · memo 다음");
});
test("becoming a row clamps the current selection, subsequent searches and reverse selections", () => {
  let state = make();
  expect(state.selection.main.head).toBe(at);
  expect(drawnAt(state, 1)).toEqual({ from: 0, to: at - 1 });
  for (const [anchor, head] of [
    [0, at + 2],
    [at + 2, 1],
    [0, 5],
  ] as const) {
    const tr = state.update({ selection: { anchor, head }, userEvent: "select.search" });
    expect(tr.newSelection.main.anchor).toBe(Math.max(at, anchor));
    expect(tr.newSelection.main.head).toBe(Math.max(at, head));
  }
  state = state.update({ effects: layer.reconfigure([]) }).state;
  state = state.update({ selection: { anchor: 0, head: at + 2 } }).state;
  expect(state.selection.main.from).toBe(0);
  expect(state.field(rowNote)).toBe(true);
});
test.each(["input.type", "delete.cut", "delete.selection", "input.paste", "input.replace.all"])(
  "%s only replaces the body",
  (userEvent) => {
    const state = make();
    const insert = userEvent.startsWith("delete") ? "" : "새";
    const tr = state.update({
      changes: { from: 0, to: at + 2, insert },
      selection: { anchor: insert.length },
      userEvent,
    });
    expect(tr.newDoc.toString()).toBe(prefix + insert);
    expect(tr.newSelection.main.head).toBe(at + insert.length);
    let restored = tr.state;
    expect(
      undo({
        state: restored,
        dispatch: (tr) => {
          restored = tr.state;
        },
      }),
    ).toBe(true);
    expect(restored.doc.toString()).toBe(prefix + body);
  },
);
test("only changes touching the body survive a replacement of all matches", () => {
  const state = make();
  expect(
    state
      .update({
        changes: [
          { from: 2, to: 6, insert: "x" },
          { from: at, to: at + 1, insert: "글" },
        ],
        userEvent: "input.replace.all",
      })
      .newDoc.toString(),
  ).toBe(prefix + "글문");
  expect(state.update({ changes: { from: at - 1, to: at }, userEvent: "delete.backward" }).docChanged).toBe(false);
  expect(
    make(front)
      .update({ changes: { from: front.length, insert: "첫" }, userEvent: "input.type" })
      .newDoc.toString(),
  ).toBe(prefix + "첫");
});
