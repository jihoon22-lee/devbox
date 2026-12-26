/** The marks and numbers of list items, and the lines that hang under them. */
import { ChangeSet, type EditorState, type Text } from "@codemirror/state";
import { columnOf, gapEnd } from "../editor/touch";
import type { SyntaxNode } from "../markdown/language";
import { CODE, dedented } from "./shape";
import { inside, siblings, type Unit } from "./unit";

export interface Edit {
  from: number;
  to: number;
  insert: string;
}

export interface Mark {
  /** What stands in front of it: blanks, or also the mark of the item it is in. */
  lead: string;
  /** As it stands there: `-`, `2.`. */
  text: string;
  /** `2` of `2.`, as it is written. */
  number?: string;
  /** `.` of `2.` */
  end?: string;
}

/** The mark of an item. */
export function markOf(doc: Text, { from, node }: Unit): Mark | null {
  const line = doc.lineAt(from).text;
  // The node of an item begins in front of the blanks that it has more than it needs.
  const lead = line.slice(0, (node?.getChild("ListMark")?.from ?? from) - from);
  const [text, number, end] = /^(?:[-*+]|(\d{1,9})([.)]))(?=[ \t]|$)/.exec(line.slice(lead.length)) ?? [];
  return text === undefined ? null : { lead, text, number, end };
}

export const width = (blanks: string) => columnOf(blanks, blanks.length);
export const blanksOf = (line: string) => /^[ \t]*/.exec(line)?.[0] ?? "";

/** The column that the text of an item begins at, whose mark ends at `end`. Without a text it is the next one. */
export function textColumn(line: string, end: number): number {
  const at = gapEnd(line, end);
  return at === line.length ? columnOf(line, end) + 1 : columnOf(line, at);
}

/** The lines of the code in an item but for the first of each, with the column that their text begins at. */
function codeIn(doc: Text, node: SyntaxNode | null): Map<number, number> {
  const found = new Map<number, number>();
  const look = (node: SyntaxNode) => {
    if (!CODE.test(node.name)) return node.name === "Blockquote" ? undefined : inside(node).forEach(look);
    const first = doc.lineAt(node.from);
    for (let at = first.to + 1; at <= node.to && at <= doc.length; at = doc.lineAt(at).to + 1)
      found.set(at, columnOf(first.text, node.from - first.from));
  };
  if (node) look(node);
  return found;
}

/**
 * Puts an item behind other blanks and gives it another mark. All its lines go as far as it goes, and what
 * stands under its text goes with the text when the mark gets wider, or it would be no part of the item any more.
 */
export function hung(doc: Text, unit: Unit, lead: string, text: string): Edit[] {
  const mark = markOf(doc, unit);
  if (!mark) return [];
  const edits: Edit[] = [];
  const put = (from: number, was: string, now: string) => {
    let same = 0;
    while (same < was.length && was[same] === now[same]) same++;
    if (was !== now) edits.push({ from: from + same, to: from + was.length, insert: now.slice(same) });
  };
  const line = doc.lineAt(unit.from);
  put(line.from, mark.lead, lead);
  put(line.from + mark.lead.length, mark.text, text);

  const rest = line.text.slice(mark.lead.length + mark.text.length);
  const [stood, stands] = [width(mark.lead), width(lead)];
  const under = textColumn(line.text, line.text.length - rest.length);
  const wider = textColumn(lead + text + rest, lead.length + text.length) - stands - (under - stood);
  if (stands === stood && !wider) return edits;
  const code = codeIn(doc, unit.node);
  for (let at = line.to + 1; at <= unit.to; ) {
    const { from, to, text } = doc.lineAt(at);
    at = to + 1;
    const blanks = blanksOf(text);
    const edge = code.get(from) ?? Number.POSITIVE_INFINITY;
    const blank = blanks.length === text.length;
    // In code they are a part of the text where they reach over its edge, before or after.
    if (blank && width(blanks) <= Math.min(edge, edge + stands - stood + wider)) continue;
    const column = Math.min(width(blanks), edge);
    // A line that is less far in goes on with the text above it wherever it stands.
    const wanted = Math.max(0, column - stood + stands + (blank || column >= under ? wider : 0));
    if (wanted === column) continue;
    // The blanks of the code itself stay as they are. Other lines keep their tabs where these reach as far.
    const own = code.has(from) ? dedented(blanks, column) : "";
    const tabbed = lead + (column < stood ? "" : dedented(blanks, stood)) + " ".repeat(Math.max(0, wider));
    const filled = stands > wanted ? " ".repeat(wanted) : lead + " ".repeat(wanted - stands);
    put(from, blanks, code.has(from) || width(tabbed) !== wanted ? filled + own : tabbed);
  }
  return edits;
}

/** Gives an item another mark where it stands. */
export const remarked = (doc: Text, unit: Unit, text: string): Edit[] =>
  hung(doc, unit, markOf(doc, unit)?.lead ?? "", text);

/** The same mark with another number. */
export const numbered = (mark: Mark, number: number | string) => `${number}${mark.end}`;

/** Whether the numbers of a list go up by one. Those of `1. 1. 1.` are left as they are. */
export function counts(doc: Text, items: readonly Unit[]): boolean {
  const first = items[0] && markOf(doc, items[0])?.number;
  return (
    first !== undefined && items.every((item, index) => Number(markOf(doc, item)?.number) === Number(first) + index)
  );
}

/** The mark of an item that comes behind `last`: its bullet, or the next number. */
export function markBehind(state: EditorState, last: Unit): string {
  const mark = markOf(state.doc, last);
  if (mark?.number === undefined) return mark?.text ?? "-";
  return numbered(mark, counts(state.doc, siblings(state, last)) ? Number(mark.number) + 1 : mark.number);
}

/** Numbers `items` on from `number`. */
export function numberedFrom(doc: Text, items: readonly Unit[], number: number): Edit[] {
  return items.flatMap((item, index) => {
    const mark = markOf(doc, item);
    return mark?.number === undefined || Number(mark.number) === number + index
      ? []
      : remarked(doc, item, numbered(mark, number + index));
  });
}

/** The text of a block with `edits` of it made, and where a place in it has gone. */
export function edited(doc: Text, unit: Unit, edits: readonly Edit[]): { text: string; at(pos: number): number } {
  const set = ChangeSet.of(
    edits.map(({ from, to, insert }) => ({ from: from - unit.from, to: to - unit.from, insert })),
    unit.to - unit.from,
  );
  return { text: set.apply(doc.slice(unit.from, unit.to)).toString(), at: (pos) => set.mapPos(pos - unit.from, 1) };
}
