/**
 * Text that changes outside the editor while it is open. During a composition it is held back, so that
 * the text of the store is always the text of the editor and what is held here.
 */
import { isolateHistory } from "@codemirror/commands";
import { diff } from "@codemirror/merge";
import {
  ChangeSet,
  type ChangeSpec,
  type EditorState,
  type Extension,
  StateEffect,
  StateField,
  type TransactionSpec,
} from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { quiet, whenQuiet } from "./composition";
import { fromStore } from "./editorExtensions";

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

/**
 * The difference of two texts as changes that lie apart. `diff` splits no surrogate pair. `presentableDiff`
 * would widen a change to the whole word: over the syllable that is composed, or over the cursor.
 */
export function outsideChanges(from: string, to: string): ChangeSpec[] {
  return diff(from, to, { scanLimit: 500, timeout: 100 }).map(({ fromA, toA, fromB, toB }) => ({
    from: fromA,
    to: toA,
    insert: to.slice(fromB, toB),
  }));
}

/** The text for the store: the editor's, with what is held put in. */
export function fullText(state: EditorState): string {
  return (heldChanges(state)?.apply(state.doc) ?? state.doc).toString();
}

/** What is held and what leads on from there to `text`. */
function changesTo(state: EditorState, text: string): ChangeSet | null {
  const waiting = heldChanges(state);
  const now = fullText(state);
  const next = sameLines(text);
  if (now === next) return waiting;
  const more = ChangeSet.of(outsideChanges(now, next), now.length);
  return waiting ? waiting.compose(more) : more;
}

/** One step for the undo, which the user's typing before and after does not join. No filter may alter it. */
const putIn = (changes: ChangeSet): TransactionSpec => ({
  changes,
  effects: hold.of(null),
  annotations: [fromStore.of(true), isolateHistory.of("full")],
  filter: false,
});

/** Makes the text of a state that is not on screen `text`. */
export function takeOutside(state: EditorState, text: string): TransactionSpec | null {
  const changes = changesTo(state, text);
  return changes && putIn(changes);
}

/** Brings the new text of the store into the editor. During a composition it is held. */
export function bringIn(view: EditorView, text: string): void {
  const changes = changesTo(view.state, text);
  if (!changes) return;
  if (quiet(view)) view.dispatch(putIn(changes));
  else if (changes !== heldChanges(view.state)) {
    // First: when the edit view fails on the change, the dispatch may throw what the screen's callback threw.
    whenQuiet(view, () => flushOutside(view));
    view.dispatch({ effects: hold.of(changes), filter: false });
  }
}

/** Puts in what is held, now. */
export function flushOutside(view: EditorView): void {
  const changes = heldChanges(view.state);
  if (changes) view.dispatch(putIn(changes));
}

/** The state with what is held put in: for a state that leaves the screen. */
export function settled(state: EditorState): EditorState {
  const changes = heldChanges(state);
  return changes ? state.update(putIn(changes)).state : state;
}
