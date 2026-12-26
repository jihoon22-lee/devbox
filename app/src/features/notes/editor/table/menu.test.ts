import { history, redo, undo } from "@codemirror/commands";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import { createSlot } from "../../database/slot";
import { noteLanguage } from "../../markdown/language";
import { noteHost } from "../guard";
import { editLayer } from "../index";
import { editTable } from "./grid";
import { enterTable } from "./keys";
import { tableItems } from "./menu";

const language = await noteLanguage();
const text = "| 가 | 나 |\n|---|---|\n| 1 | 2 |";
const say = vi.fn();
function make(doc = text) {
  const state = EditorState.create({
    doc,
    extensions: [
      language,
      history(),
      editLayer,
      noteHost.of({
        database: createSlot(),
        newDatabase() {},
        source() {},
        docId: () => "a",
        say,
        menu: vi.fn(),
        render: vi.fn(),
        copy: vi.fn(),
        follow: vi.fn(),
        leave: vi.fn(),
      }),
    ],
  });
  return new EditorView({ state, parent: document.body });
}
test("a menu refuses stale text and omits impossible edits", async () => {
  const view = make("| 가 |\n|---|");
  try {
    view.dispatch(enterTable(0, { row: 0, column: 0 }));
    await Promise.resolve();
    const items = tableItems(view);
    expect(items.map((i) => i.label)).toEqual(["아래에 행 추가", "왼쪽에 열 추가", "오른쪽에 열 추가", "표"]);
    expect(editTable(view, "removeRow")).toBe(false);
    expect(editTable(view, "removeColumn")).toBe(false);
    view.dispatch({ changes: { from: 2, insert: "새" } });
    items[0]!.onSelect();
    expect(say).toHaveBeenCalledWith("블록의 글이 바뀌었습니다. 다시 선택해 주세요.", false);
    expect(view.state.doc.lines).toBe(2);
  } finally {
    view.destroy();
  }
});
test.each([
  ["rowAbove", "1행 1열"],
  ["rowBelow", "2행 1열"],
  ["columnLeft", "1행 2열"],
  ["columnRight", "1행 3열"],
  ["removeRow", "머리글 2열"],
  ["removeColumn", "1행 1열"],
] as const)("%s with one undo, one redo and focus", async (edit, label) => {
  const view = make();
  try {
    view.dispatch(enterTable(0, { row: 1, column: 1 }));
    await Promise.resolve();
    expect(editTable(view, edit)).toBe(true);
    await Promise.resolve();
    expect(document.activeElement?.ariaLabel).toBe(label);
    const after = view.state.doc.toString();
    expect(after).not.toBe(text);
    undo(view);
    await Promise.resolve();
    expect(view.state.doc.toString()).toBe(text);
    expect(document.activeElement?.ariaLabel).toBe("1행 2열");
    redo(view);
    await Promise.resolve();
    expect(view.state.doc.toString()).toBe(after);
    expect(document.activeElement?.ariaLabel).toBe(label);
  } finally {
    view.destroy();
  }
});
