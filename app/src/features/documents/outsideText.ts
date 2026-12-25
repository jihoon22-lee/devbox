/**
 * Text that changes outside the editor while it is open. During a composition it is held back, so that
 * the text of the store is always the text of the editor and what is held here.
 */
import { isolateHistory } from "@codemirror/commands";
import { diff } from "@codemirror/merge";
import {
  ChangeSet,
  EditorSelection,
  type EditorState,
  type Extension,
  Facet,
  StateEffect,
  StateField,
  Text,
  Transaction,
  type TransactionSpec,
} from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import type { TextEdit } from "../../rpc/gen/rpc";
import { quiet, whenQuiet } from "./composition";
import { fromStore } from "./editorExtensions";

/** A nested editor holds the outer cursor at its block's start and composes at its own caret. */
export const nestedCursor = Facet.define<{ from: number; at: number } | null, { from: number; at: number } | null>({
  combine: (values) => values[0] ?? null,
});

export const frontApart = Facet.define<(from: Text, to: Text) => readonly [from: number, to: number] | null>();

const hold = StateEffect.define<ChangeSet | null>();
/** The changes not put in yet, for the text the editor has now. */
const held = StateField.define<ChangeSet | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(hold)) return effect.value;
    // A new row header precedes even a first syllable typed at offset zero.
    if (value && tr.docChanged && tr.changes.touchesRange(0) && tr.startState.facet(frontApart).length) {
      const pair = parts(tr.startState, tr.startState.doc, value.apply(tr.startState.doc));
      if (pair && pair[0] === 0 && pair[1] > 0) return value.map(tr.changes, true);
    }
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

/** Find the same complete line in both notes. A rewrite may touch one neighbour but not the other. */
function anchor(from: string, to: string, open: number) {
  const unique = (text: string, part: string) => {
    const first = text.indexOf(part);
    return first < 0 || text.indexOf(part, first + 1) >= 0 ? -1 : first;
  };
  const left = Math.max(0, from.lastIndexOf("\n", open - 1));
  const right = toLineEnd(from, open);
  const check = (start: number, end: number) => {
    if (end - start > 4096) return null;
    const part = from.slice(start, end);
    const match = unique(to, part);
    if (match < 0 || unique(from, part) !== start) return null;
    if (start === 0 && match && from[0] !== "\n" && to[match - 1] !== "\n") return null;
    if (
      end === from.length &&
      from[end - 1] !== "\n" &&
      match + part.length < to.length &&
      to[match + part.length] !== "\n"
    )
      return null;
    return { start, end, match };
  };
  let start = left;
  let stop = right;
  let found = check(left, right);
  for (let depth = 0; !found && depth < 8; depth++) {
    if (start === 0 && stop === from.length) break;
    start = Math.max(0, from.lastIndexOf("\n", start - 1));
    stop = toLineEnd(from, stop);
    found = check(start, right) ?? check(left, stop) ?? check(start, stop);
  }
  return found;
}

function toLineEnd(text: string, at: number) {
  const end = text.indexOf("\n", at);
  return end < 0 ? text.length : end + 1;
}

/** A coarse replacement cannot map an interior caret. Split around verified unchanged text. */
function aroundComposition(
  from: string,
  to: string,
  open: number,
  change: { from: number; to: number; insert: string },
) {
  const found = anchor(from, to, open);
  if (found) {
    const { start, end, match } = found;
    return [
      ...differences(from.slice(0, start), to.slice(0, match)),
      ...differences(from.slice(end), to.slice(match + end - start), end),
    ];
  }
  // Even if every line repeats, both edits can be confined to the two boundary lines.
  // Prove it by comparing the entire intervening run, without searching for a match in it.
  const a = toLineEnd(from, change.from);
  const b = from.lastIndexOf("\n", change.to - 1);
  const c = toLineEnd(to, change.from);
  const d = to.lastIndexOf("\n", change.from + change.insert.length - 1);
  if (a < open && open <= b && from.slice(a, b) === to.slice(c, d))
    return [...differences(from.slice(0, a), to.slice(0, c)), ...differences(from.slice(b), to.slice(d), b)];
  return null;
}

/** A change that took away the composed syllable and put it back would double it with the next key. */
function aligned(from: string, to: string, open: number) {
  const changes = differences(from, to);
  const syllable = from.charAt(open - 1);
  const over = changes.find((c) => c.from < open && open <= c.to);
  if (!over || /[\uD800-\uDFFF]/.test(syllable)) return changes;
  if (over.to - over.from > MAX_SPAN || over.insert.length > MAX_SPAN) return aroundComposition(from, to, open, over);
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

export function outsideChanges(from: string, to: string, open = 0) {
  return aligned(from, to, open) ?? differences(from, to);
}

/** Repeated text may have several equivalent diffs. Prefer the daemon's actual UTF-16 edits. */
function exact(from: Text, to: string, open: number, edits?: readonly TextEdit[]) {
  if (!edits || edits.some((e) => e.toUtf16 > from.length || (e.fromUtf16 < open && open <= e.toUtf16))) return null;
  const changes = ChangeSet.of(
    edits.map(({ fromUtf16, toUtf16, text }) => ({ from: fromUtf16, to: toUtf16, insert: sameLines(text) })),
    from.length,
  );
  return changes.apply(from).toString() === to ? changes : null;
}

/** The text for the store: the editor's, with what is held put in. */
export function fullText(state: EditorState): string {
  return (heldChanges(state)?.apply(state.doc) ?? state.doc).toString();
}

function parts(state: EditorState, from: Text, to: Text) {
  for (const split of state.facet(frontApart)) {
    const pair = split(from, to);
    if (pair) return pair;
  }
  return null;
}

/** Compare each side separately so a repeated body word is never mistaken for part of a property. */
function splitChanges(state: EditorState, from: Text, to: Text, open: number) {
  const pair = parts(state, from, to);
  if (!pair) return null;
  const [a, b] = pair;
  const before = aligned(from.sliceString(0, a), to.sliceString(0, b), open <= a ? open : 0);
  const body = aligned(from.sliceString(a), to.sliceString(b), Math.max(0, open - a));
  if (!before || !body) return undefined;
  const prefix = ChangeSet.of(before, from.length);
  const rest = ChangeSet.of(
    body.map(({ from, to, insert }) => ({ from: from + b, to: to + b, insert })),
    prefix.newLength,
  );
  return { prefix, rest, a, b };
}

/** What is held and what leads on from there to `text`. */
function changesTo(state: EditorState, text: string, composed = false, edits?: readonly TextEdit[]) {
  const waiting = heldChanges(state);
  const base = waiting?.apply(state.doc) ?? state.doc;
  const now = base.toString();
  const next = sameLines(text);
  if (now === next) return waiting;
  const head = state.facet(nestedCursor)?.at ?? state.selection.main.head;
  const open = composed ? (waiting?.mapPos(head) ?? head) : 0;
  let more = exact(base, next, open, edits);
  if (!more && state.facet(frontApart).length) {
    const split = splitChanges(state, base, Text.of(next.split("\n")), open);
    if (split === undefined) return undefined;
    if (split) more = split.prefix.compose(split.rest);
  }
  if (!more) {
    const ranges = aligned(now, next, open);
    if (!ranges) return undefined;
    more = ChangeSet.of(ranges, now.length);
  }
  return waiting ? waiting.compose(more) : more;
}

/** An ambiguous rewrite or disk reload must wait before the store accepts it. */
export function needsQuiet(view: EditorView, text: string, edits?: readonly TextEdit[]): boolean {
  return !quiet(view) && changesTo(view.state, text, true, edits) === undefined;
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

/** A single view update with a non-undoable prefix and a normal body history step. */
function transactions(state: EditorState, changes: ChangeSet) {
  const open = state.facet(nestedCursor)?.at ?? state.selection.main.head;
  const split = state.facet(frontApart).length
    ? splitChanges(state, state.doc, changes.apply(state.doc), heldChanges(state) ? open : 0)
    : null;
  if (!split || split.prefix.empty) return [state.update(putIn(state, changes))];
  const { prefix, rest, a, b } = split;
  const first = putIn(state, prefix);
  // Inserting the first front matter at the very first cursor shifts the body with it.
  if (!first.selection && state.selection.ranges.some((r) => r.from === a)) {
    first.selection = EditorSelection.create(
      state.selection.ranges.map((r) => {
        const mapped = r.map(prefix);
        const move = (old: number, next: number) => (old === a ? b : next);
        return EditorSelection.range(move(r.anchor, mapped.anchor), move(r.head, mapped.head));
      }),
      state.selection.mainIndex,
    );
  }
  const front = state.update({
    ...first,
    annotations: [fromStore.of(true), isolateHistory.of("full"), Transaction.addToHistory.of(false)],
  });
  const body = front.state.update(putIn(front.state, rest));
  return [front, body];
}

/** Makes the text of a state that is not on screen `text`. */
export function takeOutside(state: EditorState, text: string) {
  const changes = changesTo(state, text);
  return changes ? transactions(state, changes) : null;
}

/** Brings the new text of the store into the editor. During a composition it is held. */
export function bringIn(view: EditorView, text: string, edits?: readonly TextEdit[]): void {
  const now = quiet(view);
  const changes = changesTo(view.state, text, !now, edits);
  if (changes === undefined) {
    // No correspondence: never map the next jamo into an unrelated replacement.
    const base = fullText(view.state);
    whenQuiet(view, () => {
      if (fullText(view.state) === base) bringIn(view, text, edits);
    });
    return;
  }
  if (!changes) return;
  if (now) view.dispatch(transactions(view.state, changes));
  else if (changes !== heldChanges(view.state)) {
    // First: when the edit view fails on the change, the dispatch may throw what the screen's callback threw.
    whenQuiet(view, () => flushOutside(view));
    view.dispatch({ effects: hold.of(changes), filter: false });
  }
}

/** Puts in what is held, now. */
export function flushOutside(view: EditorView): void {
  const changes = heldChanges(view.state);
  if (changes) view.dispatch(transactions(view.state, changes));
}

/** The state with what is held put in: for a state that leaves the screen. */
export function settled(state: EditorState): EditorState {
  const changes = heldChanges(state);
  return changes ? transactions(state, changes).at(-1)!.state : state;
}
