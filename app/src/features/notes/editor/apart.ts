/**
 * Text that begins on an empty line stands by itself. Markdown reads the line right below a list, a quote or a table
 * as more of it, and the line below a text as more of that text: a blank line goes between where one is missing.
 */
import { ensureSyntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, Prec, type Transaction } from "@codemirror/state";
import type { Command, EditorView, PluginValue, ViewUpdate } from "@codemirror/view";
import { whenQuiet } from "../../documents/composition";
import { frontEnd } from "../markdown/front";
import { noteParser, type SyntaxNode } from "../markdown/language";
import { continueList, inCode } from "./caret";
import { keys, plugin, soon } from "./guard";

/** Typed to go on with the quote or the table above. */
const JOINS = /^(?:>|\|)/;
/** May still become an item, or is the word of the `/` list. */
const WAITS = /^(?:[-*+]|\d{1,9}[.)]?|\/[^\s/]{0,20})$/;
/** Not code and HTML: a blank line in them would be a part of what the user wrote. */
const TEXT = /^(?:Paragraph|SetextHeading\d|Task|TableHeader|TableRow|TableDelimiter|LinkReference)$/;
const TAKES = /^(?:BulletList|OrderedList|Blockquote|Table)$/;
/** So much below is read to tell what the next line is by itself. */
const READ = 1000;

/** The outermost text that the line at `pos` is in; null for an item, a heading and the like that begins there. */
function textAt(tree: { resolveInner(pos: number, side: 1): SyntaxNode }, pos: number): SyntaxNode | null {
  let found: SyntaxNode | null = null;
  for (let node: SyntaxNode | null = tree.resolveInner(pos, 1); node?.parent; node = node.parent) {
    if (node.name === "ListItem" && node.from >= pos) return null;
    if (TEXT.test(node.name)) found = node;
  }
  return found;
}

const NOTHING = { above: null, below: null };
/**
 * Where a blank line is missing around the text on the line of `pos`: `above` is the end of the line above it, `below`
 * the start of the one below. Null when that is not known yet. `left`: the cursor is on another line by now.
 */
export function missing(
  state: EditorState,
  pos: number,
  left = false,
): { above: number | null; below: number | null } | null {
  const { doc } = state;
  const line = doc.lineAt(pos);
  if (!/^\S/.test(line.text) || JOINS.test(line.text) || line.from < frontEnd(doc)) return NOTHING;
  if (!left && WAITS.test(line.text)) return null;
  const upper = line.number > 1 ? doc.line(line.number - 1) : null;
  const next = line.number < doc.lines ? doc.line(line.number + 1) : null;
  const tree = ensureSyntaxTree(state, next?.to ?? line.to, 50);
  const own = tree && textAt(tree, line.from);
  if (!own) return NOTHING;

  let outer: SyntaxNode = own;
  while (outer.parent?.parent) outer = outer.parent;
  // The new row of a table is a text of its own.
  const taken = TAKES.test(outer.name) && outer.from < line.from && (outer.name === "Table" || own.from < line.from);
  const above = upper?.text.trim() && taken ? upper.to : null;

  let below: number | null = null;
  if (next?.text.trim() && own.to > line.to && own.to >= next.from) {
    // A text that was there before may go on with this one, and all else may not become a part of it.
    const alone = noteParser.parse(doc.sliceString(next.from, Math.min(doc.length, next.from + READ)));
    const text = alone.topNode.firstChild?.name === "Paragraph" && !/^ {0,3}=+[ \t]*$/.test(next.text);
    if (!text) below = next.from;
  }
  return { above, below };
}

const typed = (tr: Transaction) => !tr.docChanged || tr.isUserEvent("input") || tr.isUserEvent("delete");

/** Watches the text that was begun last on an empty line, until the cursor leaves it. */
class Begun implements PluginValue {
  /** The start of its first line, and a place on its last one. Of what is typed they are on the same line. */
  private text: { from: number; to: number } | null = null;
  /** On the last line of a text that something may have to come below. */
  private last: number | null = null;
  private unwait = () => {};

  constructor(private readonly view: EditorView) {}

  update({ docChanged, selectionSet, changes, transactions, startState, state }: ViewUpdate) {
    if (!docChanged && !selectionSet) return;
    // What an undo or somebody else puts in its place is not the text that the user began.
    if (!transactions.every(typed)) {
      if (this.text && changes.touchesRange(this.text.from, this.text.to)) this.text = null;
      if (this.last !== null && changes.touchesRange(this.last)) this.last = null;
    }
    if (this.text) this.text = { from: changes.mapPos(this.text.from, -1), to: changes.mapPos(this.text.to, 1) };
    if (this.last !== null) this.last = changes.mapPos(this.last, 1);
    if (transactions.some((tr) => tr.isUserEvent("input.block"))) this.text = null;
    else if (transactions.some((tr) => tr.docChanged && tr.isUserEvent("input")))
      changes.iterChanges((from, to, start, end) => {
        if (from === to && !startState.doc.lineAt(from).length) this.text = { from: start, to: end };
      });
    if (!this.text) return;
    const { head } = state.selection.main;
    const left = state.doc.lineAt(head).from !== state.doc.lineAt(this.text.from).from;
    soon(this.view, () => this.look(left));
  }

  destroy() {
    this.unwait();
    this.text = this.last = null;
  }

  private look(left: boolean) {
    const { view, text } = this;
    if (!text || view.state.readOnly) return;
    const need = missing(view.state, text.from, left);
    if (left) this.text = null;
    if (!need) return;
    this.last = text.to;
    // Also while a syllable is open: it is not on the line that changes, and nothing else is sent then.
    if (need.above !== null) this.part(need.above);
    this.unwait();
    this.unwait = whenQuiet(view, () => soon(view, () => this.lookBelow()));
  }

  private lookBelow() {
    const { view, last } = this;
    this.last = null;
    if (last === null || view.state.readOnly) return;
    const below = missing(view.state, last, true)?.below ?? null;
    if (below !== null) this.part(below);
  }

  /** One step to undo with the text. */
  private part(at: number) {
    this.view.dispatch({ changes: { from: at, insert: "\n" }, userEvent: "input.type.compose" });
  }
}

/** The marks in front of the text of a line. */
const MARKS = /^(?:[ \t]+|>[ \t]?|(?:[-*+]|\d{1,9}[.)])[ \t]+(?:\[[ xX]\][ \t]+)?)+/;

/** Breaks the line within the text of an item or a quote: the new one begins at the same column. */
const breakLine: Command = (view) => {
  const { state } = view;
  const { main, ranges } = state.selection;
  const line = state.doc.lineAt(main.from);
  const marks = MARKS.exec(line.text)?.[0] ?? "";
  if (state.readOnly || ranges.length > 1 || !marks || main.from < line.from + marks.length) return false;
  if (inCode(state, main.from)) return false;
  const lead = marks.replace(/\[[ xX]\][ \t]+/, "").replace(/[^>\s]/g, " ");
  view.dispatch({
    changes: { from: main.from, to: main.to, insert: `\n${lead}` },
    selection: { anchor: main.from + 1 + lead.length },
    userEvent: "input",
    scrollIntoView: true,
  });
  return true;
};

export const apart: Extension = [
  plugin((view) => new Begun(view)),
  Prec.high(keys([{ key: "Enter", run: continueList, shift: breakLine }])),
];
