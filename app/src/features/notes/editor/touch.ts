import type { EditorState, Text } from "@codemirror/state";
import { fromStore } from "../../documents/editorExtensions";
import { calloutOn } from "../markdown/callouts";
import { frontEnd } from "../markdown/front";
import { noteParser } from "../markdown/language";
import { field } from "./guard";
import { held } from "./held";

/** The column of `text[at]`; a tab goes to the next fourth one. */
export function columnOf(text: string, at: number): number {
  let column = 0;
  for (let i = 0; i < at; i++) column += text[i] === "\t" ? 4 - (column % 4) : 1;
  return column;
}

/** Where the blanks end that belong to the list mark before `at`: one only when code begins behind them. */
export function gapEnd(text: string, at: number): number {
  let end = at;
  while (text[end] === " " || text[end] === "\t") end++;
  return end < text.length && columnOf(text, end) - columnOf(text, at) > 4 ? at + 1 : end;
}

/** A line can be the whole of a note. The marks it begins with are in this much of it. */
const LOOKED_AT = 1000;

/** The cursor of a note just opened: where the text of the first line behind the front matter begins. */
export function start(doc: Text): number {
  const body = frontEnd(doc);
  const line = doc.lineAt(body);
  // Front matter that the note ends with, without a line break.
  if (body > line.from) return body;
  const text = line.text.slice(0, LOOKED_AT);
  const tree = noteParser.parse(text);
  for (let at = 0; ; ) {
    let mark = at;
    while (text[mark] === " " || text[mark] === "\t") mark++;
    const { name, from, to } = tree.resolveInner(mark, 1);
    if (from !== mark || !/^(QuoteMark|ListMark|TaskMarker|HeaderMark)$/.test(name)) {
      const callout = calloutOn(text);
      return line.from + (callout && at === callout.from ? callout.to : at);
    }
    if (name === "HeaderMark") return line.from + to + /^[ \t]*/.exec(text.slice(to))![0].length;
    at = name === "ListMark" ? gapEnd(text, to) : /[ \t]/.test(text[to] ?? "") ? to + 1 : to;
  }
}

/**
 * Whether the user has put the cursor somewhere. Until then a note just opened shows none of its marks. The
 * screen of the note has this field too, or it would begin anew each time the edit view is put on.
 */
export const placed = field<boolean>({
  create: ({ doc, selection }) => !selection.main.empty || selection.main.head !== start(doc),
  update: (value, tr) => value || (!tr.annotation(fromStore) && (tr.docChanged || !!tr.selection)),
  empty: true,
  moved: () => true,
});

/** When marks show: some selection touches `from`..`to`. */
export function touches(state: EditorState, from: number, to: number): boolean {
  return state.field(placed, false) !== false && state.selection.ranges.some((r) => r.from <= to && r.to >= from);
}

/** A cursor touches the block, or a selection begins or ends inside it, even when locked. */
export function cursorIn(state: EditorState, from: number, to: number): boolean {
  if (state.field(placed, false) === false) return false;
  const inside = (at: number) => from < at && at < to;
  return state.selection.ranges.some((r) =>
    r.empty ? from <= r.head && r.head <= to : inside(r.from) || inside(r.to),
  );
}

/** When a drawn block opens as its source. */
export function entered(state: EditorState, from: number, to: number): boolean {
  if (state.field(held, false)?.from === from || state.readOnly || !cursorIn(state, from, to)) return false;
  return !/^ {0,3}(?:`{3,}|~{3,})[ \t]*devbox-db(?:\s|$)/.test(state.doc.lineAt(from).text);
}
