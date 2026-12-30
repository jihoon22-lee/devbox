/** What the filter beside hidden text makes of a transaction. The keys are in `e2e/note-editor-folds.spec.ts`. */
import { deleteCharBackward, history, undo } from "@codemirror/commands";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState, type TransactionSpec } from "@codemirror/state";
import { EditorView, keymap, runScopeHandlers } from "@codemirror/view";
import { expect, test } from "vitest";
import { codeColors } from "../../../ui/code/theme";
import { documentId, layerSlot, withLayer } from "../../documents/editorLayer";
import { inLine, lines } from "../blocks/test-notes";
import { noteLanguage } from "../markdown/language";
import { blocks, hiddenFolds } from "./blocks";
import { foldRules } from "./foldRules";
import { foldAt, folding, folds } from "./folds";
import { held } from "./held";
import { editLayer } from "./index";
import { placed } from "./touch";

const language = await noteLanguage();
const NOTE = "글⏎⏎# 가⏎하나⏎⏎둘⏎# 나⏎셋⏎";
/** The note with `# 가` folded: its end is seen at 6, and what is hidden goes up to 12. */
function folded(note = NOTE): EditorState {
  let state = EditorState.create({ doc: lines(note), extensions: [language, history(), blocks, foldRules] });
  ensureSyntaxTree(state, state.doc.length, 10_000);
  state = state.update({}).state;
  const fold = foldAt(state, 3) ?? expect.fail("no fold");
  return state.update(folding(state, fold, true)).state;
}
const [LINE, SEEN, END] = [3, 6, 12];

test.each<[string, TransactionSpec, [number, number]]>([
  ["a cursor at its end", { selection: { anchor: END } }, [SEEN, SEEN]],
  ["a cursor in it", { selection: { anchor: 8 } }, [8, 8]],
  ["a cursor on the next line", { selection: { anchor: END + 1 } }, [END + 1, END + 1]],
  ["a press beside the line", { selection: { anchor: END }, userEvent: "select.pointer" }, [SEEN, SEEN]],
  ["a drag to beside it", { selection: { anchor: 0, head: END }, userEvent: "select.pointer" }, [0, SEEN]],
  ["one from beside it upward", { selection: { anchor: END, head: 0 }, userEvent: "select.pointer" }, [SEEN, 0]],
  ["one from beside it down", { selection: { anchor: END, head: 15 }, userEvent: "select.pointer" }, [END, 15]],
  ["three clicks", { selection: { anchor: LINE, head: END + 1 }, userEvent: "select.pointer" }, [LINE, SEEN]],
  ["a drag over it", { selection: { anchor: 0, head: 15 }, userEvent: "select.pointer" }, [0, 15]],
  ["all of the note", { selection: { anchor: 0, head: 18 }, userEvent: "select" }, [0, 18]],
  ["up to its end by keys", { selection: { anchor: 0, head: END }, userEvent: "select" }, [0, END]],
])("%s", (_, spec, want) => {
  const { selection } = folded().update(spec).state;
  expect([selection.main.anchor, selection.main.head]).toEqual(want);
});

test("a multiline search ending at EOF reveals nested folds until an ordinary selection", () => {
  const note = "글⏎⏎# 가⏎## 나⏎본문";
  const state = folded(note);
  const inner = foldAt(state, note.indexOf("##"))!;
  const both = state.update(folding(state, inner, true)).state;
  const selection = { anchor: note.indexOf("가"), head: note.length };
  const hit = both.update({ selection, userEvent: "select.search" }).state;
  expect(hit.selection.main.toJSON()).toEqual(selection);
  expect(hit.doc.toString()).toBe(lines(note));
  expect(hiddenFolds(hit)).toEqual([]);
  expect(hiddenFolds(hit.update({}).state)).toEqual([]);
  expect(hiddenFolds(hit.update({ selection, userEvent: "select" }).state)).toMatchObject([{ at: LINE }]);
});

test("a source search reveals only its current hit until a new selection, edit or fold", () => {
  const doc = lines("# 가⏎본문⏎# 나⏎끝");
  const second = doc.indexOf("# 나");
  const state = EditorState.create({
    doc,
    extensions: [language, history(), documentId.of("source-search"), folds, held, placed, layerSlot.of(codeColors)],
  });
  ensureSyntaxTree(state, doc.length, 5000);
  let edit = withLayer(state.update({}).state, editLayer);
  for (const at of [0, second]) edit = edit.update(folding(edit, foldAt(edit, at)!, true)).state;
  const hidden = (state: EditorState) => hiddenFolds(withLayer(state, editLayer)).map((fold) => fold.at);
  expect(hidden(edit)).toEqual([0, second]);

  const source = withLayer(edit, undefined);
  const first = { anchor: 2, head: second - 1 };
  const hit = source.update({ selection: first, userEvent: "select.search" }).state;
  expect(hidden(hit)).toEqual([second]);
  const next = hit.update({ selection: { anchor: second + 2, head: doc.length }, userEvent: "select.search" }).state;
  expect(hidden(next)).toEqual([0]);
  expect(hidden(hit.update({ selection: first, userEvent: "select" }).state)).toEqual([0, second]);
  expect(hidden(hit.update({ changes: { from: 2, insert: "새" } }).state)).toEqual([0, second + 1]);

  const back = withLayer(hit, editLayer);
  const opened = back.update(folding(back, foldAt(back, second)!, false)).state;
  expect(hidden(opened)).toEqual([0]);
  expect(hidden(withLayer(opened, undefined))).toEqual([0]);
  expect(opened.doc).toBe(state.doc);
});

test("an expanded front matter comment has no fold button", () => {
  const doc = "---\n# comment\nname: one\n---\n# body\ntext";
  const view = new EditorView({ doc, extensions: [language, blocks, foldRules] });
  try {
    ensureSyntaxTree(view.state, doc.length, 5000);
    view.dispatch({ selection: { anchor: 5 } });
    const buttons = [...view.dom.querySelectorAll(".cm-note-fold")];
    expect(buttons.map((button) => view.state.doc.lineAt(view.posAtDOM(button)).text)).toEqual(["# body"]);
  } finally {
    view.destroy();
  }
});

test("it is hidden again when the cursor leaves it", () => {
  const state = folded();
  const inside = state.update({ selection: { anchor: 8 } }).state;
  expect(hiddenFolds(inside)).toEqual([]);
  expect(hiddenFolds(inside.update({ selection: { anchor: 0 } }).state)).toEqual(hiddenFolds(state));
  // One end of what is selected in it, and all of it.
  expect(hiddenFolds(state.update({ selection: { anchor: 0, head: 8 } }).state)).toEqual([]);
  expect(hiddenFolds(state.update({ selection: { anchor: 0, head: 15 } }).state)).toEqual(hiddenFolds(state));
});

test.each<[string, number, number, string, boolean]>([
  ["Backspace behind it", END, END + 1, "delete.backward", false],
  ["Delete at the end of the line", SEEN, SEEN + 1, "delete.forward", false],
  ["a word forward", SEEN, 9, "delete.forward.word", false],
  ["a word backward", 11, END + 1, "delete.backward", false],
  ["the last letter of the line", SEEN - 1, SEEN, "delete.backward", true],
  ["the next letter behind it", END + 1, END + 2, "delete.forward", true],
  ["a block", LINE, END + 1, "delete.block", true],
  ["text that is typed over it", SEEN, END, "input.type", true],
])("%s", (_, from, to, userEvent, goes) => {
  const state = folded();
  const next = state.update({ changes: { from, to }, userEvent }).state;
  expect(next.doc.length).toBe(state.doc.length - (goes ? to - from : 0));
  if (!goes) expect(hiddenFolds(next)).toEqual([]);
});

test.each([
  ["Delete", SEEN],
  ["Control+Delete", SEEN],
  ["Backspace", END + 1],
  ["Shift+Backspace", END + 1],
  ["Control+Backspace", END + 1],
])("%s beside it shows it", (keys, at) => {
  const rest = keymap.of([{ key: "Backspace", run: deleteCharBackward }]);
  const state = EditorState.create({ doc: folded().doc, extensions: [language, editLayer, rest] });
  const view = new EditorView({ state });
  ensureSyntaxTree(view.state, view.state.doc.length, 10_000);
  view.dispatch({ selection: { anchor: 0 } });
  view.dispatch(folding(view.state, foldAt(view.state, LINE) ?? expect.fail("no fold"), true));
  view.dispatch({ selection: { anchor: at } });
  expect(hiddenFolds(view.state)).toHaveLength(1);
  const [key = "", modifier] = keys.split("+").reverse();
  const event = { key, ctrlKey: modifier === "Control", shiftKey: modifier === "Shift" };
  expect(runScopeHandlers(view, new KeyboardEvent("keydown", event), "editor")).toBe(true);
  expect(inLine(view.state.doc.toString())).toBe(NOTE);
  expect([hiddenFolds(view.state), view.state.selection.main.head]).toEqual([[], at]);
  view.destroy();
});

test("a selection over it is deleted with it, and one undo gives all of it back", () => {
  const state = folded().update({ selection: { anchor: 0, head: 15 } }).state;
  let next = state;
  const view = { state, dispatch: (tr: { state: EditorState }) => (next = tr.state) } as unknown as EditorView;
  deleteCharBackward(view);
  expect(inLine(next.doc.toString())).toBe("나⏎셋⏎");
  undo({ state: next, dispatch: (tr) => (next = tr.state) });
  expect(next.doc.eq(state.doc)).toBe(true);
});

test("a syllable that is composed is let through as it is", () => {
  const state = folded().update({ selection: { anchor: SEEN } }).state;
  const tr = state.update({
    changes: { from: SEEN, insert: "ㄱ" },
    selection: { anchor: SEEN + 1 },
    userEvent: "input.type.compose.start",
  });
  expect(inLine(tr.newDoc.toString())).toBe("글⏎⏎# 가ㄱ⏎하나⏎⏎둘⏎# 나⏎셋⏎");
  expect(hiddenFolds(tr.state)).toMatchObject([{ from: SEEN + 1, to: END + 1 }]);
});
