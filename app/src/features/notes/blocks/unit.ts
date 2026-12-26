/** Blocks as whole lines: what the commands of a note move, copy, delete and change. */
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import type { EditorState, Text } from "@codemirror/state";
import { bodyStart } from "../editor/front";
import type { SyntaxNode } from "../markdown/language";

/** From the start of its first line to the end of its last one. The front matter is of the kind "front". */
export interface Unit {
  kind: string;
  from: number;
  to: number;
  item: boolean;
  node: SyntaxNode | null;
}

const LIST = /^(?:Bullet|Ordered)List$/;
const HOLDS = /^(?:BulletList|OrderedList|ListItem|Blockquote)$/;
const MARK = /^(?:ListMark|QuoteMark)$/;
const TEXT = /^(?:Paragraph|LinkReference)$/;
/** What goes on with the text of a footnote right above it, whatever the editor's grammar makes of it. */
const GOES_ON = /^(?:Paragraph|LinkReference|SetextHeading[12])$/;
/** The first line of a footnote. The editor's grammar has no footnotes: they are text and code to it. */
const FOOTNOTE = /^ {0,3}\[\^[^[\]]+\]:/;

export function span(doc: Text, node: SyntaxNode, item = false): Unit {
  // Code without an end reaches over the last line break.
  const ends = node.to > node.from && doc.sliceString(node.to - 1, node.to) === "\n" ? node.to - 1 : node.to;
  return { kind: node.name, from: doc.lineAt(node.from).from, to: doc.lineAt(ends).to, item, node };
}

/** The blocks in a list, an item or a quote; of any other block none. */
export function inside(node: SyntaxNode): SyntaxNode[] {
  const found: SyntaxNode[] = [];
  if (!HOLDS.test(node.name)) return found;
  for (let child = node.firstChild; child; child = child.nextSibling) if (!MARK.test(child.name)) found.push(child);
  return found;
}

/** The text of a node, cut in front of each footnote that begins in it. */
function pieces(doc: Text, node: SyntaxNode): Unit[] {
  const whole = span(doc, node);
  if (!TEXT.test(node.name)) return [whole];
  const found: Unit[] = [];
  let from = whole.from;
  for (const line of doc.iterLines(doc.lineAt(whole.from).number, doc.lineAt(whole.to).number + 1)) {
    const last = found.at(-1);
    if (FOOTNOTE.test(line)) found.push({ ...whole, kind: "Footnote", from });
    else if (!last) found.push({ ...whole });
    from += line.length + 1;
    (found.at(-1) as Unit).to = from - 1;
  }
  return found;
}

/**
 * The top-level blocks from the node `first` on. A footnote is one with the text right below it and with all
 * that is indented under it. Without `whole` the last node may be cut, and what it may belong to is left out.
 */
export function* blocksOf(doc: Text, first: SyntaxNode | null, whole = true): Generator<Unit> {
  let last: Unit | undefined;
  for (let node = first; node; node = node.nextSibling) {
    const cut = !whole && !node.nextSibling;
    for (const piece of pieces(doc, node)) {
      const joins =
        last?.kind === "Footnote" &&
        (piece.kind === "CodeBlock" || (GOES_ON.test(piece.kind) && piece.from === last.to + 1));
      if (last && !joins) yield last;
      if (cut) return;
      last = last && joins ? { ...last, to: piece.to } : piece;
    }
  }
  if (last) yield last;
}

/** The node to read the blocks from: in front of `node` when that may be a part of a footnote. */
function head(doc: Text, node: SyntaxNode, body: number): SyntaxNode {
  let first = node;
  for (let above = first.prevSibling; above && above.from >= body; above = first.prevSibling) {
    const tight = GOES_ON.test(first.name) && doc.lineAt(first.from).from === span(doc, above).to + 1;
    if (first.name !== "CodeBlock" && !tight) break;
    first = above;
  }
  return first;
}

/** So much more than what is asked for is parsed at first, so that the block at its end is read whole. */
const AHEAD = 2000;

/** Asks the tree there is, then more and more of it for up to `wait` ms, until there is an answer. */
function asked<T>(
  state: EditorState,
  upto: number,
  wait: number,
  ask: (top: SyntaxNode, whole: boolean) => T | undefined,
): T | "unread" {
  const { length } = state.doc;
  const until = Date.now() + wait;
  let tree = syntaxTree(state);
  let whole = tree.length >= length;
  for (let reach = Math.min(length, upto + AHEAD); ; reach = Math.min(length, reach * 2)) {
    const answer = ask(tree.topNode, whole);
    if (answer !== undefined) return answer;
    const left = until - Date.now();
    const more = whole || left <= 0 ? null : ensureSyntaxTree(state, reach, left);
    if (!more) return "unread";
    tree = more;
    whole = reach === length;
  }
}

/** The innermost item of `list` with the text at `at`. Of items that begin on one line it is the outermost. */
function itemAt(doc: Text, list: SyntaxNode, at: number): SyntaxNode | null {
  let found: SyntaxNode | null = null;
  for (let node: SyntaxNode | null = list; node && LIST.test(node.name); ) {
    const item: SyntaxNode | null = node.childAfter(at);
    if (!item || item.from > at) break;
    if (!found || doc.lineAt(item.from).from !== doc.lineAt(found.from).from) found = item;
    node = item.childAfter(at);
  }
  return found;
}

/**
 * The list item at `pos` with all that is under it, or the top-level block; null on a blank line. A quote is
 * one block with the lists in it. `wait`: so many ms the parser may take.
 */
export function unitAt(state: EditorState, pos: number, wait = 200): Unit | null | "unread" {
  const { doc } = state;
  const body = bodyStart(state);
  if (body) {
    const to = doc.sliceString(body - 1, body) === "\n" ? body - 1 : body;
    if (pos <= to) return { kind: "front", from: 0, to, item: false, node: null };
  }
  const line = doc.lineAt(pos);
  const at = line.from + (/^[ \t]*/.exec(line.text)?.[0].length ?? 0);
  if (at === line.to) return null;
  return asked(state, line.to, wait, (top, whole) => {
    const node = top.childAfter(at);
    if (!node || node.from > line.to) return whole ? null : undefined;
    // To the editor's grammar the front matter is text as well, and code can begin in it and go on below.
    if (node.from < body) return null;
    if (!LIST.test(node.name)) {
      for (const unit of blocksOf(doc, head(doc, node, body), whole)) if (unit.to >= at) return unit;
      return undefined;
    }
    if (!node.nextSibling && !whole) return undefined;
    const item = itemAt(doc, node, at);
    return item && span(doc, item, true);
  });
}

/**
 * The top-level blocks between `from` and `to` with `more` of them on either side. A list is one of them, and
 * the front matter is none.
 */
export function around(state: EditorState, from: number, to: number, more: number, wait = 200): Unit[] | "unread" {
  const { doc } = state;
  const body = bodyStart(state);
  return asked(state, to, wait, (top, whole) => {
    const near = top.childAfter(from) ?? top.lastChild;
    if (!near) return whole ? [] : undefined;
    let first = head(doc, near, body);
    for (;;) {
      const found: Unit[] = [];
      let behind = 0;
      for (const unit of blocksOf(doc, first, whole)) {
        if (unit.from > to) behind++;
        if (unit.from >= body && behind <= more) found.push(unit);
        if (behind && behind >= more) break;
      }
      if (!whole && behind < Math.max(1, more)) return undefined;
      const above = found.findIndex((unit) => unit.to >= from);
      const before = above < 0 ? found.length : above;
      if (before >= more || !first.prevSibling || first.prevSibling.from < body)
        return found.slice(Math.max(0, before - more));
      first = head(doc, first.prevSibling, body);
    }
  });
}

/** The blocks a block can change places with, in order and with itself: the items of its list, or the top level. */
export function siblings(state: EditorState, unit: Unit): Unit[] {
  const { doc } = state;
  const list = unit.item && unit.node?.parent;
  if (list) return inside(list).map((item) => span(doc, item, true));
  const all = around(state, 0, doc.length, 0);
  return all === "unread" ? [] : all;
}
