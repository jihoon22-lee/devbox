import { history, undo } from "@codemirror/commands";
import { EditorState } from "@codemirror/state";
import { EditorView, runScopeHandlers } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import type { Spot } from "../blocks/insert";
import { defaultDefinition } from "../database/defaultDefinition";
import { createSlot } from "../database/slot";
import { noteLanguage } from "../markdown/language";
import { noteHost } from "./guard";
import { editLayer } from "./index";
import { insertDatabase } from "./slash";

const language = await noteLanguage();
const line = "앞\n\n";
const word = "/데이터";
function opened() {
  const ask = vi.fn<(spot: Spot) => void>();
  const host = {
    database: createSlot(),
    newDatabase: ask,
    source() {},
    docId: () => "note",
    render: async () => document.createDocumentFragment(),
    copy() {},
    leave() {},
    follow() {},
    say() {},
    menu() {},
  };
  const state = EditorState.create({ doc: line, extensions: [language, history(), noteHost.of(host), editLayer] });
  const view = new EditorView({ state, parent: document.body });
  view.dispatch({
    changes: { from: line.length, insert: word },
    selection: { anchor: line.length + word.length },
    userEvent: "input.type",
  });
  runScopeHandlers(view, new KeyboardEvent("keydown", { key: "Enter", keyCode: 13 }), "editor");
  expect(ask).toHaveBeenCalledOnce();
  expect(view.state.doc.toString()).toBe(line + word);
  expect(view.contentDOM.hasAttribute("aria-activedescendant")).toBe(false);
  return { view, spot: ask.mock.calls[0]![0] };
}
test("a slash follows earlier edits and one undo restores the slash and the surrounding text", () => {
  const { view, spot } = opened();
  try {
    view.dispatch({ changes: { from: 0, insert: "더 " } });
    expect(insertDatabase(view, spot, "ops")).toBeTypeOf("function");
    expect(view.state.doc.toString()).toBe(
      "더 " + line + "```devbox-db\n" + defaultDefinition("ops").trimEnd() + "\n```\n",
    );
    expect(undo(view)).toBe(true);
    expect(view.state.doc.toString()).toBe("더 " + line + word);
  } finally {
    view.destroy();
  }
});
test.each([
  { from: 0, insert: "~~~devbox-db\n{}\n~~~\n" },
  { from: line.length, insert: "- " },
  { from: line.length + 1, insert: "x" },
  { from: line.length + word.length, insert: "뒤" },
])("the dialog refuses a changed destination %j", (changes) => {
  const { view, spot } = opened();
  try {
    view.dispatch({ changes });
    const before = view.state.doc;
    expect(insertDatabase(view, spot, "ops")).toBe(false);
    expect(view.state.doc).toBe(before);
  } finally {
    view.destroy();
  }
});

test.each(["  ", "\t"])("trailing whitespace %j still leaves an Escape line and one undo", async (spaces) => {
  const { view, spot } = opened();
  try {
    view.dispatch({ changes: { from: view.state.doc.length, insert: spaces } });
    const original = view.state.doc.toString();
    const enter = insertDatabase(view, spot, "ops");
    if (!enter) throw new Error("missing focus handoff");
    enter();
    await Promise.resolve();
    expect(view.state.doc.toString().endsWith("\n```" + spaces + "\n")).toBe(true);
    const node = view.contentDOM.querySelector<HTMLElement>(".cm-note-database")!;
    expect(node.contains(document.activeElement)).toBe(true);
    node.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    expect(view.state.selection.main.head).toBe(view.state.doc.length);
    expect(undo(view)).toBe(true);
    expect(view.state.doc.toString()).toBe(original);
  } finally {
    view.destroy();
  }
});
