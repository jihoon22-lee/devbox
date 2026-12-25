import { deleteCharBackward, history, undo } from "@codemirror/commands";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import { fromStore } from "../../documents/editorExtensions";
import { createSlot } from "../database/slot";
import { noteLanguage } from "../markdown/language";
import { drawnAt } from "./blocks";
import { noteHost } from "./guard";
import { held } from "./held";
import { editLayer } from "./index";

const language = await noteLanguage();
const db = '~~~devbox-db\n{"id":"ops"}\n~~~';
const above = "앞 글";
const below = "뒤 글";
const doc = above + "\n" + db + "\n" + below;
const from = above.length + 1,
  to = from + db.length;
function make(head: number, anchor = head) {
  const state = EditorState.create({ doc, selection: { anchor, head }, extensions: [language, history(), editLayer] });
  ensureSyntaxTree(state, doc.length, 5000);
  return state.update({}).state;
}

test.each([
  ["Backspace below", to + 1, to, to + 1, "delete.backward"],
  ["Delete above", from - 1, from - 1, from, "delete.forward"],
  ["word backward", to + 1, to - 3, to + 1, "delete.group.backward"],
  ["word forward", from - 1, from - 1, from + 3, "delete.group.forward"],
  ["partial left", from + 5, 0, from + 5, "delete.selection"],
  ["partial right", to - 3, to - 3, doc.length, "delete.selection"],
  ["inside", from + 15, from + 15, from + 18, "delete.selection"],
] as const)("a closed block refuses %s", (_, head, start, end, userEvent) => {
  const state = make(head, userEvent === "delete.selection" ? (head === start ? end : start) : head);
  expect(drawnAt(state, from)).toEqual({ from, to });
  const tr = state.update({ changes: { from: start, to: end }, userEvent });
  expect(tr.docChanged).toBe(false);
  expect(tr.newDoc.toString()).toBe(doc);
});
test("typing and moving text into the end cannot change the invisible JSON", () => {
  for (const userEvent of ["input.type", "input.paste", "move.drop"]) {
    const tr = make(to).update({ changes: { from: to, insert: "x" }, userEvent });
    expect(tr.docChanged, userEvent).toBe(false);
  }
});
test("a whole selection may remove the block, undo restores it", () => {
  let state = make(to, from).update({ changes: { from, to }, userEvent: "delete.selection" }).state;
  expect(state.doc.toString()).toBe(above + "\n\n" + below);
  expect(
    undo({
      state,
      dispatch: (tr) => {
        state = tr.state;
      },
    }),
  ).toBe(true);
  expect(state.doc.toString()).toBe(doc);
});
test("a paste above and new lines on either side keep the whole block", () => {
  for (const [at, insert] of [
    [from - 1, " 붙임"],
    [from, "추가\n"],
    [to, "\n추가"],
  ] as const) {
    const tr = make(at).update({ changes: { from: at, insert }, userEvent: "input.paste" });
    expect(tr.newDoc.toString()).toBe(doc.slice(0, at) + insert + doc.slice(at));
  }
});
test("store changes and undo may replace part of the definition", () => {
  const pos = doc.indexOf("ops");
  for (const spec of [
    { userEvent: "input", annotations: fromStore.of(true) },
    { userEvent: "undo" },
    { userEvent: "redo" },
  ]) {
    const tr = make(0).update({ ...spec, changes: { from: pos, to: pos + 3, insert: "new" } });
    expect(tr.newDoc.toString()).toBe(doc.replace("ops", "new"));
  }
});
function mounted() {
  const database = createSlot();
  const source = vi.fn();
  const first = database.host.appendChild(document.createElement("button"));
  const host = {
    database,
    source,
    docId: () => "note",
    render: async () => document.createDocumentFragment(),
    copy() {},
    leave() {},
    follow() {},
    say() {},
    menu() {},
  };
  const state = EditorState.create({ doc, extensions: [language, noteHost.of(host), editLayer] });
  const view = new EditorView({ state, parent: document.body });
  return { view, first, source, database };
}

test("a held definition moves as a block without duplicating or replacing its host", async () => {
  const { view, first, database } = mounted();
  const press = (key: string, options: KeyboardEventInit) =>
    first.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options }));
  try {
    first.focus();
    press("ArrowDown", { altKey: true, shiftKey: true });
    expect(view.state.doc.toString()).toBe(doc);
    press("ArrowDown", { altKey: true });
    await Promise.resolve();
    const prefix = above + "\n\n" + below + "\n\n";
    expect(view.state.doc.toString()).toBe(prefix + db);
    expect(view.state.field(held)?.from).toBe(prefix.length);
    expect(view.contentDOM.contains(database.host)).toBe(true);
    expect(document.activeElement).toBe(first);
    press("ArrowUp", { altKey: true });
    await Promise.resolve();
    expect(view.state.doc.toString()).toBe(above + "\n\n" + db + "\n\n" + below);
    expect(document.activeElement).toBe(first);
    press("K", { ctrlKey: true, shiftKey: true, keyCode: 75 });
    await Promise.resolve();
    expect(view.state.doc.toString()).not.toContain(db);
    expect(database.host.isConnected).toBe(false);
  } finally {
    view.destroy();
  }
});

test("a refused edit enters the widget and a search inside keeps the source reachable", async () => {
  const { view, first, source } = mounted();
  try {
    view.dispatch({ changes: { from: to, to: to + 1 }, userEvent: "delete.backward" });
    await Promise.resolve();
    expect(document.activeElement).toBe(first);
    expect(view.state.field(held)).toEqual({ from, at: from });
    expect(view.state.selection.main.head).toBe(from);
    view.focus();
    view.dispatch({ selection: { anchor: from + 15, head: from + 18 }, userEvent: "select.search" });
    const box = view.contentDOM.querySelector(".cm-note-database")!;
    expect(box.textContent).toContain("찾은 글이 정의 안에 있습니다.");
    const action = Array.from(box.querySelectorAll("button")).find((b) => b.textContent === "원문에서 보기");
    action!.click();
    expect(source).toHaveBeenCalledWith(from + 18);
    // CodeMirror expands a partial search match to atomic boundaries on Backspace.
    expect(deleteCharBackward(view)).toBe(true);
    expect(view.state.doc.toString()).toBe(doc);
    await Promise.resolve();
    expect(view.state.field(held)).toEqual({ from, at: from });
  } finally {
    view.destroy();
  }
});

test("a composition arriving without a preparatory key keeps its text outside either edge", () => {
  for (const at of [from, to]) {
    const tr = make(at).update({ changes: { from: at, insert: "한" }, userEvent: "input.type.compose.start" });
    expect(tr.newDoc.toString()).toBe(doc.replace(db, at === from ? "한\n\n" + db : db + "\n\n한"));
    expect(tr.newSelection.main.head).toBe(tr.newDoc.toString().indexOf("한") + 1);
  }
});
