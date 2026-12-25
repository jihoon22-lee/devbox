import {
  type ChangeSpec,
  EditorSelection,
  type EditorState,
  type Extension,
  Prec,
  StateEffect,
  Text,
  Transaction,
} from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { composing, whenQuiet } from "../../documents/composition";
import { fromStore } from "../../documents/editorExtensions";
import { limitSelection } from "../../documents/editorLayer";
import { closedAt, enterAt } from "./blocks";
import { rowNote, setRowNote } from "./drawn/properties";
import { front } from "./front";
import { filter, handlers, keys, listener, soon, whenReleased } from "./guard";
import { held } from "./held";

const refused = StateEffect.define<number>();

// Only the ends of a change can cut a block or take away a line break beside it.
// Blocks strictly between them have been removed whole.
function broken(tr: Transaction) {
  const { startState: state, newDoc, changes } = tr;
  // CodeMirror expands a selection deletion over atomic ranges. A search
  // match inside a definition was never a selection of the entire block.
  if (tr.isUserEvent("delete.selection")) {
    for (const range of state.selection.ranges)
      for (const pos of [range.from, range.to]) {
        const block = closedAt(state, pos);
        if (block && block.from < pos && pos < block.to) return block.from;
      }
  }
  let at: number | undefined;
  changes.iterChangedRanges((start, end) => {
    for (const pos of [start, end]) {
      const block = closedAt(state, pos);
      if (!block || at !== undefined) continue;
      const { from, to } = block;
      // Closed front matter belongs to the note even when all visible text goes.
      if (start <= from && end >= to && !(from === 0 && state.field(front, false))) {
        // Character deletion expands to the entire atomic range at an edge.
        if (
          (tr.isUserEvent("delete.forward") || tr.isUserEvent("delete.backward")) &&
          state.selection.ranges.some((r) => r.empty && r.head >= from && r.head <= to)
        )
          at = from;
        continue;
      }
      const a = changes.mapPos(from, 1),
        b = changes.mapPos(to, -1);
      if (
        b - a !== to - from ||
        newDoc.lineAt(a).from !== a ||
        newDoc.lineAt(b).to !== b ||
        !state.doc.slice(from, to).eq(newDoc.slice(a, b))
      )
        at = from;
    }
  });
  return at;
}

function across(forward: boolean) {
  return (view: EditorView) => {
    const { selection } = view.state;
    const { head, empty } = selection.main;
    if (composing(view) || !empty || selection.ranges.length > 1) return false;
    const next = head + (forward ? 1 : -1);
    const block = closedAt(view.state, next);
    return !!block && (forward ? block.from : block.to) === next && enterAt(view, next, forward);
  };
}

/** In a row, select and edit the body only. The source layer has no such filter. */
const rowBody = filter((tr) => {
  const state = tr.startState;
  const effect = tr.effects.find((e) => e.is(setRowNote));
  if (!(effect ? effect.value : state.field(rowNote, false)) || tr.annotation(fromStore)) return tr;
  const at = state.field(front, false);
  if (!at) return tr;
  const needsLine = at === state.doc.length && state.doc.lineAt(at).from < at;
  let shift = 0;
  let changes = tr.changes;
  if (tr.docChanged) {
    const keep: ChangeSpec[] = [];
    let clipped = false;
    tr.changes.iterChanges((from, to, _c, _d, insert) => {
      if (from < at) {
        clipped = true;
        if (to <= at) return;
      }
      if (needsLine && insert.length && !insert.sliceString(0, 1).startsWith("\n")) {
        insert = Text.of(["", ""]).append(insert);
        clipped = true;
        shift = 1;
      }
      keep.push({ from: Math.max(from, at), to, insert });
    }, true);
    if (clipped) {
      changes = state.changes(keep);
      shift += at - tr.changes.mapPos(at, -1);
    }
  }
  const floor = at + (needsLine && !changes.empty ? 1 : 0);
  const length = changes.newLength;
  const move = (n: number) => Math.min(length, Math.max(floor, n + shift));
  const before = tr.newSelection;
  if (changes === tr.changes && before.ranges.every((r) => r.from >= floor)) return tr;
  const selection = EditorSelection.create(
    before.ranges.map((r) => EditorSelection.range(move(r.anchor), move(r.head))),
    before.mainIndex,
  );
  if (changes === tr.changes) return [tr, { selection, sequential: true }];
  return { changes, selection, scrollIntoView: tr.scrollIntoView, userEvent: tr.annotation(Transaction.userEvent) };
});

export function clippedSelection(state: EditorState) {
  const floor = state.field(rowNote, false) && state.field(front, false);
  if (!floor || state.selection.ranges.every((range) => range.from >= floor)) return;
  return EditorSelection.create(
    state.selection.ranges.map((r) => EditorSelection.range(Math.max(floor, r.anchor), Math.max(floor, r.head))),
    state.selection.mainIndex,
  );
}

// Check again at the clipboard boundary, including a state restored from source.
// Empty selections normally copy a whole line, which can be the closing marker.
function onlyProperties(event: ClipboardEvent, view: EditorView) {
  const { state } = view;
  const floor = state.field(rowNote, false) && state.field(front, false);
  if (!floor) return false;
  const selection = clippedSelection(state);
  const ranges = (selection ?? state.selection).ranges.filter((r) => !r.empty);
  if (!ranges.length && !selection && state.doc.lineAt(floor).from === floor) return false;
  event.preventDefault();
  if (!ranges.length || !event.clipboardData) return true;
  const text = ranges.map((r) => state.sliceDoc(r.from, r.to)).join(state.lineBreak);
  event.clipboardData.clearData();
  event.clipboardData.setData("text/plain", text);
  if (event.type === "cut" && !state.readOnly)
    view.dispatch({
      changes: ranges.map(({ from, to }) => ({ from, to })),
      scrollIntoView: true,
      userEvent: "delete.cut",
    });
  return true;
}

export const closed: Extension = [
  rowNote,
  filter((tr) => {
    if (!tr.docChanged || tr.annotation(fromStore) || !["input", "delete", "move"].some((kind) => tr.isUserEvent(kind)))
      return tr;
    const at = broken(tr);
    if (at === undefined) return tr;
    // A mobile IME may have skipped the preparatory keydown. Keep its text on
    // its own line instead of dropping an already started syllable.
    if (tr.isUserEvent("input.type.compose")) {
      const block = closedAt(tr.startState, at);
      const { main, ranges } = tr.startState.selection;
      const pos = main.head;
      if (block && ranges.length === 1 && main.empty && (pos === block.from || pos === block.to)) {
        const after = pos === block.to;
        let count = 0,
          text = "";
        tr.changes.iterChanges((from, to, _c, _d, inserted) => {
          count++;
          if (from === pos && to === pos) text = inserted.toString();
        }, true);
        if (count === 1 && text)
          return {
            changes: { from: pos, insert: after ? "\n\n" + text : text + "\n\n" },
            selection: { anchor: pos + text.length + (after ? 2 : 0) },
            userEvent: "input.type.compose",
          };
      }
    }
    return { effects: refused.of(at) };
  }),
  rowBody,
  limitSelection.of(clippedSelection),
  listener(({ view, transactions, state }) => {
    for (const tr of transactions)
      for (const effect of tr.effects)
        if (effect.is(refused)) {
          soon(view, () =>
            whenQuiet(view, () => {
              if (view.state.doc === state.doc && view.state.selection.eq(state.selection) && view.dom.isConnected)
                enterAt(view, effect.value, state.selection.main.head <= effect.value);
            }),
          );
        }
  }),
  Prec.high(
    keys([
      { key: "ArrowRight", run: across(true) },
      { key: "ArrowLeft", run: across(false) },
    ]),
  ),
  handlers({
    copy: onlyProperties,
    cut: onlyProperties,
    beforeinput(event, view) {
      const place = view.state.field(held, false);
      if (event.inputType.startsWith("history") && place && closedAt(view.state, place.from)) {
        event.preventDefault();
        return true;
      }
    },
    mousedown(event, view) {
      if (event.button !== 0 || event.shiftKey || event.ctrlKey || event.metaKey || event.altKey || composing(view))
        return;
      whenReleased(view, (up) => {
        if (up.type !== "mouseup" || Math.hypot(up.clientX - event.clientX, up.clientY - event.clientY) > 4) return;
        soon(view, () => {
          if (!view.hasFocus || composing(view)) return;
          const { main, ranges } = view.state.selection;
          const block = closedAt(view.state, main.head);
          if (block && main.empty && ranges.length === 1 && (main.head === block.from || main.head === block.to))
            enterAt(view, main.head, main.head === block.from);
        });
      });
    },
  }),
];
