/**
 * What a heading or a callout hides when it is folded, and which ones the user has set. The text stays as it is,
 * also the sign of a callout.
 */
import { syntaxTree } from "@codemirror/language";
import {
  type ChangeDesc,
  type EditorState,
  MapMode,
  type SelectionRange,
  StateEffect,
  type Text,
  type TransactionSpec,
} from "@codemirror/state";
import { span } from "../blocks/unit";
import { calloutOn } from "../markdown/callouts";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { front } from "./front";
import { field } from "./guard";

/** `at` is where the line begins, `from` where it ends, `to` the end of the text to hide. `closed`: by the file and the user. */
export interface Fold {
  at: number;
  from: number;
  to: number;
  closed: boolean;
}

export const setFold = StateEffect.define<{ at: number; closed: boolean }>({
  map: ({ at, closed }, changes) => ({ at: changes.mapPos(at, 1), closed }),
});

/** A search reveals every fold it crosses. Keep that distinction while the edit layer is off. */
export const searchSelection = field<boolean>({
  create: () => false,
  update(active, tr) {
    if (tr.selection) return tr.isUserEvent("select.search");
    return active && !tr.docChanged && !tr.effects.some((effect) => effect.is(setFold));
  },
  empty: false,
  moved: () => false,
});

/** The sign of a callout to fold; empty for every other line. */
const signOf = (line: string) => calloutOn(line)?.fold ?? "";
/** Whether the file has the line folded. */
const shut = (line: string) => signOf(line) === "-";

/** With the first letter of a line that the user has set, the line is forgotten. */
function carried(value: ReadonlySet<number>, changes: ChangeDesc): Set<number> {
  const found = new Set<number>();
  for (const at of value) {
    const now = changes.mapPos(at, 1, MapMode.TrackAfter);
    if (now !== null) found.add(now);
  }
  return found;
}

/**
 * Where the lines begin that the user has set otherwise than the file. The screen of the note has this field too,
 * so that it is kept while the source is shown.
 */
export const folds = field<ReadonlySet<number>>({
  create: () => new Set(),
  update(value, tr) {
    const now = tr.docChanged && value.size ? carried(value, tr.changes) : value;
    const set = tr.effects.filter((effect) => effect.is(setFold));
    if (!set.length) return now;
    const next = new Set(now);
    for (const { value } of set)
      if (value.closed !== shut(tr.newDoc.lineAt(value.at).text)) next.add(value.at);
      else next.delete(value.at);
    return next;
  },
  empty: new Set(),
  moved: carried,
  provide: () => searchSelection,
});

/** The level of a heading, underlined or not. */
export const levelOf = ({ name }: SyntaxNode): number | undefined => {
  const level = /^(?:ATX|Setext)Heading([1-6])$/.exec(name)?.[1];
  return level ? Number(level) : undefined;
};

/** The end of what is under a heading: up to the next one that is as high, or to the last block. */
function sectionEnd(doc: Text, heading: SyntaxNode, level: number): number | undefined {
  let last: SyntaxNode | undefined;
  for (let node = heading.nextSibling; node; node = node.nextSibling) {
    if ((levelOf(node) ?? 7) <= level) return last && doc.lineAt(node.from).from - 1;
    last = node;
  }
  return last && span(doc, last).to;
}

/**
 * What the top-level block `node` folds; up to `from` when there is nothing to hide. `ifClosed`: null when it is
 * open, and then its end is not looked for.
 */
export function foldOf(state: EditorState, node: SyntaxNode, ifClosed = false): Fold | null {
  const level = node.name.startsWith("ATX") ? levelOf(node) : undefined;
  const quote = node.name === "Blockquote";
  if (!level && !quote) return null;
  const { doc } = state;
  const { from: at, to: from, text } = doc.lineAt(node.from);
  if (quote && !signOf(text)) return null;
  const closed = !!state.field(folds, false)?.has(at) !== shut(text);
  if (ifClosed && !closed) return null;
  return { at, from, to: level ? (sectionEnd(doc, node, level) ?? from) : span(doc, node).to, closed };
}

/** Whether the top-level block has a button to fold it: something stands under it. */
export function canFold(state: EditorState, node: SyntaxNode): boolean {
  const { doc } = state;
  if (node.from < (state.field(front, false) ?? frontEnd(doc))) return false;
  if (node.name === "Blockquote") {
    const { text, to } = doc.lineAt(node.from);
    return !!signOf(text) && span(doc, node).to > to;
  }
  const level = node.name.startsWith("ATX") ? levelOf(node) : undefined;
  const next = level && node.nextSibling;
  return !!next && (levelOf(next) ?? 7) > level;
}

/** What the line at `pos` folds, as far as the note is parsed by now. Null when it has nothing to hide. */
export function foldAt(state: EditorState, pos: number): Fold | null {
  const line = state.doc.lineAt(pos);
  if (line.from < (state.field(front, false) ?? frontEnd(state.doc))) return null;
  const node = syntaxTree(state).topNode.childAfter(line.from);
  const fold = node && node.from >= line.from && node.from <= line.to ? foldOf(state, node) : null;
  return fold && fold.to > fold.from ? fold : null;
}

/** Whether a fold has to be open for a selection: the cursor is in it, or one end of what is selected. */
export function holds({ from, to }: Fold, range: SelectionRange, search = false): boolean {
  if (search && !range.empty) return range.from < to && from < range.to;
  const inside = (pos: number) => from < pos && pos < to;
  return range.empty ? from < range.head && range.head <= to : inside(range.from) || inside(range.to);
}

/**
 * The innermost fold that `pos` is in: a callout that folds, or a heading, which holds all that is under it.
 * Null when a heading without a fold is nearest and no higher one is above it.
 */
export function foldAround(state: EditorState, pos: number): Fold | null {
  let least = 7;
  const { doc } = state;
  for (let node = syntaxTree(state).topNode.childBefore(doc.lineAt(pos).to + 1); node; node = node.prevSibling) {
    const level = levelOf(node) ?? 7;
    const quote = node.name === "Blockquote" && pos <= span(doc, node).to;
    if (level >= least && !quote) continue;
    least = Math.min(least, level);
    const fold = foldAt(state, node.from);
    if (fold) return fold;
  }
  return null;
}

/** Folds or unfolds. A cursor in what is folded goes to the end of the line that stays. */
export function folding({ selection }: EditorState, fold: Fold, closed: boolean): TransactionSpec {
  const goes = closed && selection.ranges.some((range) => holds(fold, range));
  return {
    effects: setFold.of({ at: fold.at, closed }),
    ...(goes && { selection: { anchor: fold.from } }),
  };
}
