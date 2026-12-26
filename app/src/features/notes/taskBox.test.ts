import { history, undo, undoDepth } from "@codemirror/commands";
import { EditorSelection, EditorState, Transaction, type TransactionSpec } from "@codemirror/state";
import { expect, test } from "vitest";
import { toggleTask } from "./taskBox";

const TEXT = "- [ ] 하나\n- [x] 둘\n- [X] 셋\n- [] 넷\n";
const open = (cursor = 0) =>
  EditorState.create({ doc: TEXT, extensions: history(), selection: EditorSelection.cursor(cursor) });
const box = (n: number) => [...TEXT.matchAll(/\[/g)][n]?.index as number;
const press = (state: EditorState, at: number, checked?: boolean) =>
  state.update(toggleTask(state, at, checked) as TransactionSpec);

test.each([
  [0, "- [x] 하나\n- [x] 둘\n- [X] 셋\n- [] 넷\n"],
  [1, "- [ ] 하나\n- [ ] 둘\n- [X] 셋\n- [] 넷\n"],
  [2, "- [ ] 하나\n- [x] 둘\n- [ ] 셋\n- [] 넷\n"],
])("box %i turns over by one letter and the cursor stays", (n, after) => {
  for (let cursor = 0; cursor <= TEXT.length; cursor++) {
    const tr = press(open(cursor), box(n));
    expect(tr.newDoc.toString()).toBe(after);
    expect(tr.newSelection.main.head).toBe(cursor);
    expect(tr.annotation(Transaction.userEvent)).toBe("input.check");
  }
});

test("a box that is already as asked stays: a capital X too", () => {
  expect(press(open(), box(0), true).newDoc.toString()).toContain("- [x] 하나");
  for (const [n, checked] of [
    [0, false],
    [1, true],
    [2, true],
  ] as const)
    expect(press(open(), box(n), checked).docChanged).toBe(false);
});

test("where no box is, nothing is to be done", () => {
  const state = open();
  for (const at of [box(3), box(0) + 1, 0, TEXT.length, TEXT.length + 10]) expect(toggleTask(state, at)).toBeNull();
});

test("each press is one step of its own for the undo", () => {
  let state = open();
  for (const n of [0, 1, 2]) state = press(state, box(n)).state;
  expect(undoDepth(state)).toBe(3);
  undo({ state, dispatch: (tr) => (state = tr.state) });
  expect(state.doc.toString()).toBe("- [x] 하나\n- [ ] 둘\n- [X] 셋\n- [] 넷\n");
});

test("what is typed right behind a pressed box is another step", () => {
  let state = press(open(), box(0)).state;
  state = state.update({ changes: { from: box(0) + 2, insert: "!" }, userEvent: "input.type" }).state;
  undo({ state, dispatch: (tr) => (state = tr.state) });
  expect(state.doc.toString()).toBe(TEXT.replace("[ ]", "[x]"));
});
