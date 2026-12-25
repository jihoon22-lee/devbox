/**
 * Text that changes outside the editor while it is open. During a composition it is held back, so that
 * the text of the store is always the text of the editor and what is held here.
 */
import { isolateHistory } from "@codemirror/commands";
import { diff } from "@codemirror/merge";
import {
  ChangeSet,
  type EditorState,
  type Extension,
  Facet,
  StateEffect,
  StateField,
  type TransactionSpec,
} from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { quiet, whenQuiet } from "./composition";
import { fromStore } from "./editorExtensions";

/** A nested editor holds the outer cursor at its block's start and composes at its own caret. */
export const nestedCursor = Facet.define<{ from: number; at: number } | null, { from: number; at: number } | null>({
  combine: (values) => values[0] ?? null,
});

const hold = StateEffect.define<ChangeSet | null>();
/** The changes not put in yet, for the text the editor has now. */
const held = StateField.define<ChangeSet | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(hold)) return effect.value;
    // At one place the user's text comes first: text put in behind the cursor must not split the word.
    return value && tr.docChanged ? value.map(tr.changes) : value;
  },
});
export const outsideText: Extension = held;

export const heldChanges = (state: EditorState): ChangeSet | null => state.field(held, false) ?? null;

/** The lines of a text as the editor counts them. The daemon leaves a CR that stands alone in the text. */
const sameLines = (text: string) => text.replace(/\r\n?/g, "\n");

// CodeMirror searches for a shared middle before checking its scan limit. With repeated lines
// that search alone is quadratic. Bound its input after taking off the unchanged ends.
const MAX_SPAN = 16_000;
function differences(from: string, to: string, at = 0): { from: number; to: number; insert: string }[] {
  if (Math.max(from.length, to.length) > MAX_SPAN) {
    let start = 0;
    let a = from.length;
    let b = to.length;
    while (start < a && start < b && from[start] === to[start]) start++;
    if (start && /[\uD800-\uDBFF]/.test(from.charAt(start - 1))) start--;
    while (a > start && b > start && from[a - 1] === to[b - 1]) {
      a--;
      b--;
    }
    if (/[\uDC00-\uDFFF]/.test(from.charAt(a))) {
      a++;
      b++;
    }
    if (Math.max(a, b) - start > MAX_SPAN) return [{ from: at + start, to: at + a, insert: to.slice(start, b) }];
    return differences(from.slice(start, a), to.slice(start, b), at + start);
  }
  // presentableDiff could widen a change over the syllable being composed.
  return diff(from, to, { scanLimit: 500, timeout: 100 }).map(({ fromA, toA, fromB, toB }) => ({
    from: at + fromA,
    to: at + toA,
    insert: to.slice(fromB, toB),
  }));
}

/**
 * The difference of two texts as changes that lie apart. `open` is the place behind a syllable that is
 * composed: a change that took it away and put the same one in again would double it with the next key.
 */
export function outsideChanges(from: string, to: string, open = 0) {
  const changes = differences(from, to);
  const syllable = from.charAt(open - 1);
  if (/[\uD800-\uDFFF]/.test(syllable) || !changes.some((c) => c.from < open && open <= c.to)) return changes;
  // A coarse change maps every position to its start. Keep an unchanged, unambiguous line in place.
  if (changes.some((c) => c.to - c.from > MAX_SPAN || c.insert.length > MAX_SPAN)) {
    const start = from.lastIndexOf("\n", open - 1) + 1;
    const end = from.indexOf("\n", open);
    const line = from.slice(start, end < 0 ? from.length : end);
    const match = to.indexOf(line);
    if (line && match >= 0 && match === to.lastIndexOf(line))
      return [
        ...differences(from.slice(0, start), to.slice(0, match)),
        ...differences(from.slice(start + line.length), to.slice(match + line.length), start + line.length),
      ];
  }
  // The nearest one like it in its line stays, and the texts on both sides of it are compared by themselves.
  const near = ChangeSet.of(changes, from.length).mapPos(open);
  const [at] = [to.lastIndexOf(syllable, near - 1), to.indexOf(syllable, near)]
    .filter((i) => i >= 0 && !to.slice(Math.min(i, near), Math.max(i, near)).includes("\n"))
    .sort((a, b) => Math.abs(a + 1 - near) - Math.abs(b + 1 - near));
  if (at === undefined) return changes;
  return [
    ...differences(from.slice(0, open - 1), to.slice(0, at)),
    ...differences(from.slice(open), to.slice(at + 1), open),
  ];
}

/** The text for the store: the editor's, with what is held put in. */
export function fullText(state: EditorState): string {
  return (heldChanges(state)?.apply(state.doc) ?? state.doc).toString();
}

/** What is held and what leads on from there to `text`. */
function changesTo(state: EditorState, text: string, composed = false): ChangeSet | null {
  const waiting = heldChanges(state);
  const now = fullText(state);
  const next = sameLines(text);
  if (now === next) return waiting;
  const head = state.facet(nestedCursor)?.at ?? state.selection.main.head;
  const open = composed ? (waiting?.mapPos(head) ?? head) : 0;
  const more = ChangeSet.of(outsideChanges(now, next, open), now.length);
  return waiting ? waiting.compose(more) : more;
}

/** One step for the undo, which the user's typing before and after does not join. No filter may alter it. */
function putIn(state: EditorState, changes: ChangeSet): TransactionSpec {
  const cursor = state.facet(nestedCursor);
  const selection = cursor
    ? { anchor: changes.apply(state.doc).lineAt(changes.mapPos(cursor.from, 1)).from }
    : undefined;
  return {
    changes,
    selection,
    effects: hold.of(null),
    annotations: [fromStore.of(true), isolateHistory.of("full")],
    filter: false,
  };
}

/** Makes the text of a state that is not on screen `text`. */
export function takeOutside(state: EditorState, text: string): TransactionSpec | null {
  const changes = changesTo(state, text);
  return changes && putIn(state, changes);
}

/** Brings the new text of the store into the editor. During a composition it is held. */
export function bringIn(view: EditorView, text: string): void {
  const now = quiet(view);
  const changes = changesTo(view.state, text, !now);
  if (!changes) return;
  if (now) view.dispatch(putIn(view.state, changes));
  else if (changes !== heldChanges(view.state)) {
    // First: when the edit view fails on the change, the dispatch may throw what the screen's callback threw.
    whenQuiet(view, () => flushOutside(view));
    view.dispatch({ effects: hold.of(changes), filter: false });
  }
}

/** Puts in what is held, now. */
export function flushOutside(view: EditorView): void {
  const changes = heldChanges(view.state);
  if (changes) view.dispatch(putIn(view.state, changes));
}

/** The state with what is held put in: for a state that leaves the screen. */
export function settled(state: EditorState): EditorState {
  const changes = heldChanges(state);
  return changes ? state.update(putIn(state, changes)).state : state;
}
