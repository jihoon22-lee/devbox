import { history, redo, undo } from "@codemirror/commands";
import { Compartment, EditorState, StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import spellings from "../../../../../crates/notes/tests/fixtures/row-keys.json";
import { updateSafely } from "../../documents/editorLayer";
import { bringIn, outsideText } from "../../documents/outsideText";
import { createSlot } from "../database/slot";
import { showFound } from "../foundPlace";
import { noteLanguage } from "../markdown/language";
import { drawnAt } from "./blocks";
import { maybeRow, otherProperties, rowNote, setRowNote } from "./drawn/properties";
import { noteHost } from "./guard";
import { editLayer } from "./index";

const language = await noteLanguage();
const front = "---\ndevbox-row: ops/a\nstate: a\ntags: 운영\nmemo: 다음\n---";
const prefix = front + "\n";
const body = "본문";
const at = prefix.length;
const layer = new Compartment();
function make(doc = prefix + body) {
  const state = EditorState.create({
    doc,
    extensions: [language, history(), outsideText, rowNote, layer.of(editLayer)],
  });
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

function mounted(state: EditorState) {
  return new EditorView({
    state,
    parent: document.body,
    dispatchTransactions(tr, view) {
      updateSafely(view, tr, (error) => {
        throw error;
      });
    },
  });
}
test("history cannot restore a selection in hidden properties, even from the source layer", () => {
  const pos = prefix.indexOf("ops");
  let state = make().update({ effects: layer.reconfigure([]) }).state;
  state = state.update({ selection: { anchor: pos, head: pos + 3 } }).state;
  state = state.update({
    changes: { from: pos, to: pos + 3, insert: "new" },
    selection: { anchor: pos + 3 },
    userEvent: "input.type",
  }).state;
  const view = mounted(state.update({ effects: layer.reconfigure(editLayer), filter: false }).state);
  try {
    expect(undo(view)).toBe(true);
    expect(view.state.doc.toString()).toBe(prefix + body);
    expect(view.state.selection.main.from).toBe(at);
    expect(redo(view)).toBe(true);
    expect(view.state.selection.main.from).toBe(at);
    expect(undo(view)).toBe(true);
    view.dispatch(view.state.replaceSelection("한"), { userEvent: "input.type" });
    expect(view.state.doc.toString()).toBe(prefix + "한" + body);
  } finally {
    view.destroy();
  }
});
test("unfiltered selections can copy and cut only the visible body", () => {
  const view = mounted(make());
  try {
    view.dispatch({ selection: { anchor: at + 1, head: 0 }, filter: false });
    expect(view.state.selection.main.head).toBe(at);
    for (const type of ["copy", "cut"]) {
      const event = new Event(type, { bubbles: true, cancelable: true });
      const data = new Map<string, string>();
      Object.defineProperty(event, "clipboardData", {
        value: { clearData: () => data.clear(), setData: (key: string, value: string) => data.set(key, value) },
      });
      view.contentDOM.dispatchEvent(event);
      expect(data.get("text/plain")).toBe("본");
    }
    expect(view.state.doc.toString()).toBe(prefix + "문");
  } finally {
    view.destroy();
  }
});
test("a row attached at zero leaves undo, redo and the next character in the body", () => {
  const view = mounted(make(body));
  try {
    view.dispatch({ changes: { from: 0, insert: "가" }, selection: { anchor: 1 }, userEvent: "input.type" });
    bringIn(view, prefix + "가" + body);
    expect(undo(view)).toBe(true);
    expect(view.state.doc.toString()).toBe(prefix + body);
    expect(view.state.selection.main.from).toBe(at);
    expect(redo(view)).toBe(true);
    expect(view.state.selection.main.from).toBeGreaterThanOrEqual(at);
    expect(undo(view)).toBe(true);
    view.dispatch(view.state.replaceSelection("한"), { userEvent: "input.type" });
    expect(view.state.doc.toString()).toBe(prefix + "한" + body);
  } finally {
    view.destroy();
  }
});
test("the editor and daemon agree on row key spellings", () => {
  for (const [line, expected] of spellings as [string, boolean][]) {
    expect.soft(maybeRow("---\n" + line + "\n---"), line).toBe(expected);
  }
});

test("a hit in protected row properties offers source and leaves the edit guard in place", () => {
  const say = vi.fn();
  const host = noteHost.of({
    database: createSlot(),
    newDatabase() {},
    source() {},
    docId: () => "row",
    render: async () => document.createDocumentFragment(),
    copy() {},
    leave() {},
    follow() {},
    say,
    menu() {},
  });
  const view = mounted(make().update({ effects: StateEffect.appendConfig.of(host) }).state);
  const found = { atUtf16: prefix.indexOf("운영"), text: "운영" };
  try {
    showFound(view, found, false);
    expect(say).toHaveBeenCalledWith(expect.stringContaining("속성"), true);
    view.dispatch({ changes: { from: found.atUtf16, insert: "x" } });
    expect(view.state.doc.toString()).toBe(prefix + body);
    showFound(view, { atUtf16: at, text: body }, false);
    expect(view.state.sliceDoc(view.state.selection.main.from, view.state.selection.main.to)).toBe(body);
    view.dispatch({ effects: layer.reconfigure([]) });
    showFound(view, found, false);
    expect(view.state.selection.main.from).toBe(found.atUtf16);
    expect(say).toHaveBeenCalledTimes(1);
  } finally {
    view.destroy();
  }
});
