// Turns an answer into the blocks to draw, parsing again only what a growing text changed.
import { type SyntaxNode, Tree, TreeFragment } from "@lezer/common";
import { type Cut, finishedPieces, type Piece, prepareCut, source } from "./cut";
import { hold } from "./hold";
import { own } from "./own";
import { parser } from "./parser";

/** The names of reference links (lower case, single spaces) and their addresses. */
export type Refs = ReadonlyMap<string, string>;

export type Block =
  | { kind: "node"; key: string; text: string; node: SyntaxNode; refs: Refs }
  | {
      kind: "items";
      key: string;
      text: string;
      list: SyntaxNode;
      items: SyntaxNode[];
      refs: Refs;
      first: boolean;
      start: number;
    }
  | { kind: "table"; key: string; text: string; node: SyntaxNode; refs: Refs; rest?: { text: string; count: number } }
  | { kind: "code"; key: string; info: string; code: string; closed: boolean }
  | { kind: "text"; key: string; text: string };

export interface Reading {
  readonly text: string;
  readonly blocks: readonly Block[];
  /** What is drawn together. A chunk whose blocks stayed is the same array. */
  readonly chunks: readonly (readonly Block[])[];
}

const GROUP = 40;
const TEXT = 16 * 1024;
const NO_REFS: Refs = new Map();

interface Entry {
  block: Block;
  /** Where the block stands in the source of its piece. */
  from: number;
  to: number;
  /** The reference names it looks up, and those it defines. */
  names: string[];
  defines: [string, string][];
}

interface Part {
  piece: Piece;
  /** The source was held back as the end of an open answer. */
  held: boolean;
  source: string;
  tree?: Tree;
  entries: Entry[];
  /** The definitions of all entries, and whether any of them looks a name up. */
  defines: [string, string][];
  named: boolean;
  /** For rows: the table they lengthen, as it is shown. */
  table?: { base: Block; shown: Block };
}

interface State {
  cut: Cut;
  parts: Part[];
  /** How many blocks there are after each part, and after each chunk. */
  ends: number[];
  chunkEnds: number[];
  refs: Refs;
}

const kept = new WeakMap<Reading, State>();

function part(piece: Piece, held: boolean, content: string, entries: Entry[], tree?: Tree): Part {
  const defines = entries.flatMap((found) => found.defines);
  return {
    piece,
    held,
    source: content,
    tree,
    entries,
    defines,
    // Omitted table rows may use any reference. Their cells are parsed only on expansion.
    named: entries.some((found) => found.names.length > 0 || found.block.kind === "table"),
  };
}

/** The number of the first item of a list, 1 for one of bullets. */
export function startOf(list: SyntaxNode, text: string): number {
  const mark = list.firstChild?.getChild("ListMark");
  const number = mark ? Number.parseInt(text.slice(mark.from, mark.to), 10) : 1;
  return Number.isNaN(number) ? 1 : number;
}

const isList = (node: SyntaxNode) => node.name === "BulletList" || node.name === "OrderedList";
export const name = (label: string) => label.replace(/\s+/g, " ").trim().toLowerCase();

type Parsed = Extract<Block, { refs: Refs }>;

/**
 * Only the entry and its key use source offsets. A reused block must keep neither a previous
 * version of the entire text nor a SyntaxNode whose parent still points at that version's tree.
 */
function localBlock(block: Parsed, from: number, to: number): Parsed {
  const text = own(block.text.slice(from, to));
  if (block.kind !== "items") return { ...block, text, node: block.node.toTree().topNode };
  const list = new Tree(
    block.list.type,
    block.items.map((item) => item.toTree()),
    block.items.map((item) => item.from - from),
    to - from,
  ).topNode;
  return { ...block, text, list, items: list.getChildren("ListItem") };
}

function looksUp(entry: Entry, block: Parsed) {
  const { text } = block;
  if (!text.includes("[")) return;
  const root = block.kind === "items" ? block.list : block.node;
  root.toTree().iterate({
    enter(ref) {
      if (ref.name === "LinkReference") {
        const node = ref.node;
        const label = node.getChild("LinkLabel");
        const url = node.getChild("URL");
        if (label && url) {
          const address = text.slice(url.from, url.to).replace(/^<(.*)>$/, "$1");
          entry.defines.push([name(text.slice(label.from + 1, label.to - 1)), address]);
        }
      } else if (ref.name === "Link" || ref.name === "Image") {
        const node = ref.node;
        const [open, close, paren] = node.getChildren("LinkMark");
        if (!open || !close || paren) return;
        const label = node.getChild("LinkLabel");
        const own = label && label.to - label.from > 2 ? text.slice(label.from + 1, label.to - 1) : null;
        if (own !== null) entry.names.push(name(own));
        else entry.names.push(name(text.slice(open.to, close.from)));
      }
    },
  });
}

/** Where the line before the line of `at` begins: a block above it cannot depend on what changed at `at`. */
function lineBefore(text: string, at: number): number {
  const line = at > 0 ? text.lastIndexOf("\n", at - 1) : -1;
  return line > 0 ? text.lastIndexOf("\n", line - 1) + 1 : 0;
}

/** Up to where two sources of a piece are the same. Holding back changes only the last three lines. */
function sameUpTo(before: string, after: string): number {
  let at = before.length;
  for (let lines = 0; lines < 3 && at > 0; lines++) at = before.lastIndexOf("\n", at - 1);
  at = Math.max(0, Math.min(at, after.length));
  const end = Math.min(before.length, after.length);
  while (at < end && before.charCodeAt(at) === after.charCodeAt(at)) at++;
  return at;
}

function* markdown(piece: Piece, text: string, held: boolean, prior: Part | undefined): Generator<void, Part> {
  let content = source(text, piece);
  content = own(held ? hold(content) : content);
  if (prior?.source === content) return { ...prior, piece, held };

  const changed = prior ? sameUpTo(prior.source, content) : 0;
  const safe = lineBefore(content, changed);
  const old = prior?.entries ?? [];
  let count = old.length;
  while (count && (old[count - 1] as Entry).to >= safe) count--;
  // The last of them may still go on after a blank line, and a short group of items would stay short.
  count = Math.max(0, count - 1);
  const short = ({ block }: Entry) => block.kind === "items" && block.items.length < GROUP;
  while (count > 0 && short(old[count - 1] as Entry)) count--;

  // Lezer visits the children of an open list even when it reuses their fragments. A known
  // top-level sibling after a full group starts with its own list mark and indentation.
  // Keep that unchanged group in the parse so the tail can still nest or end the list.
  const next = old[count];
  const offset =
    next?.block.kind === "items" && !next.block.first && next.to < safe && content[next.from - 1] === "\n"
      ? next.from
      : 0;
  const fragments =
    offset || !prior?.tree
      ? undefined
      : TreeFragment.applyChanges(TreeFragment.addTree(prior.tree), [
          { fromA: safe, toA: prior.source.length, fromB: safe, toB: content.length },
        ]);
  const parse = parser.startParse(content.slice(offset), fragments);
  let tree = parse.advance();
  for (; !tree; tree = parse.advance()) yield;
  // The incremental reader compares entry offsets within the original piece.
  if (offset)
    tree = new Tree(
      tree.type,
      tree.children,
      tree.positions.map((at) => at + offset),
      content.length,
    );

  let entries = old.slice(0, count);
  const changing = new Map(old.slice(count).map((entry) => [entry.from, entry]));

  const add = (from: number, to: number, found: Parsed) => {
    const known = changing.get(from);
    if (known && known.to === to && to <= changed && sameKind(known.block, found)) entries.push(known);
    else {
      const block = localBlock(found, from, to);
      const entry: Entry = { block, from, to, names: [], defines: [] };
      looksUp(entry, block);
      entries.push(entry);
    }
  };
  const key = (from: number) => String(piece.from + from);

  const last = entries.at(-1);
  let node = last ? tree.topNode.childAfter(last.to) : tree.topNode.firstChild;
  let inside = offset ? (node?.firstChild ?? null) : null;
  if (last && node && node.from < last.to) {
    if (last.block.kind === "items" && isList(node)) inside = node.childAfter(last.to);
    else {
      entries = [];
      node = tree.topNode.firstChild;
    }
  }

  for (; node; node = node.nextSibling, inside = null) {
    const list = node;
    let long = inside !== null;
    if (!long && isList(list)) {
      let items = 0;
      for (let item = list.firstChild; item && items <= GROUP; item = item.nextSibling)
        if (item.name === "ListItem") items++;
      long = items > GROUP;
    }
    if (long) {
      let first = inside === null;
      const before = entries.at(-1)?.block;
      // The number of the next item: what was typed on the first one, counted on from there.
      let number = inside && before?.kind === "items" ? before.start + before.items.length : startOf(list, content);
      let items: SyntaxNode[] = [];
      for (let item = inside ?? list.firstChild; item; ) {
        if (item.name === "ListItem") items.push(item);
        item = item.nextSibling;
        if (items.length === GROUP || (!item && items.length)) {
          const group = items;
          const from = (group[0] as SyntaxNode).from;
          add(from, (group.at(-1) as SyntaxNode).to, {
            kind: "items",
            key: key(from),
            text: content,
            list,
            items: group,
            refs: NO_REFS,
            first,
            start: number,
          });
          number += group.length;
          first = false;
          items = [];
          yield;
        }
      }
    } else {
      const block = list;
      add(block.from, block.to, {
        kind: block.name === "Table" ? "table" : "node",
        key: key(block.from),
        text: content,
        node: block,
        refs: NO_REFS,
      });
      if (entries.length % GROUP === 0) yield;
    }
  }
  // Only a complete tree can serve as the next read's fragment source.
  return part(piece, held, content, entries, offset ? undefined : tree);
}

function sameKind(a: Block, b: Block): boolean {
  if (a.kind === "items")
    return (
      b.kind === "items" &&
      a.list.name === b.list.name &&
      a.first === b.first &&
      a.start === b.start &&
      a.items.length === b.items.length
    );
  if (a.kind === "node") return b.kind === "node" && a.node.name === b.node.name;
  return a.kind === b.kind;
}

const entry = (block: Block, from: number, to: number): Entry => ({ block, from, to, names: [], defines: [] });

function code(piece: Piece & { kind: "code" }, text: string, held: boolean, prior: Part | undefined): Part {
  let body = text.slice(piece.body, piece.bodyEnd);
  // A last line of fence marks is the closing fence being typed.
  if (held && !piece.closed && !text.endsWith("\n")) {
    const line = body.lastIndexOf("\n") + 1;
    if (/^ {0,3}(?:`+|~+)[ \t\r]*$/.test(body.slice(line))) body = body.slice(0, Math.max(0, line - 1));
  }
  const old = prior?.entries[0]?.block;
  const same = old?.kind === "code" && old.info === piece.info && old.closed === piece.closed && old.code === body;
  const block: Block = same
    ? old
    : { kind: "code", key: String(piece.from), info: piece.info, code: own(body), closed: piece.closed };
  return part(piece, held, "", [entry(block, piece.from, piece.to)]);
}

function plain(piece: Piece, text: string, prior: Part | undefined): Part {
  const entries: Entry[] = [];
  for (let from = piece.from; from < piece.to; ) {
    let to = Math.min(piece.to, from + TEXT);
    // Not between the halves of one character.
    const last = text.charCodeAt(to - 1);
    if (to < piece.to && last >= 0xd800 && last < 0xdc00) to--;
    const old = prior?.entries[entries.length];
    entries.push(
      old && old.to === to
        ? old
        : entry({ kind: "text", key: String(from), text: own(text.slice(from, to)) }, from, to),
    );
    from = to;
  }
  return part(piece, false, "", entries);
}

const samePairs = (a: [string, string][], b: [string, string][]) =>
  a.length === b.length && a.every(([key, url], i) => b[i]?.[0] === key && b[i]?.[1] === url);

/** The first definition of a name holds, across the pieces. The map is the old one while it says the same. */
function refsOf(parts: Part[], state: State | undefined, start: number): Refs {
  const before = state?.parts ?? [];
  const stale =
    !state ||
    before.slice(parts.length).some((old) => old.defines.length > 0) ||
    parts.slice(start).some((now, i) => {
      const old = before[start + i];
      return now !== old && !samePairs(now.defines, old?.defines ?? []);
    });
  if (!stale) return state.refs;
  const refs = new Map<string, string>();
  for (const { defines } of parts) for (const [key, url] of defines) if (!refs.has(key)) refs.set(key, url);
  const known = state?.refs;
  const same = known && known.size === refs.size && [...refs].every(([key, url]) => known.get(key) === url);
  return same ? known : refs;
}

// A reused block must not keep the whole map from an earlier version of the answer.
// Only tables need every definition, since more rows can be parsed on expansion.
function usedRefs(block: Parsed, names: string[], refs: Refs): Refs {
  if (block.kind === "table") return refs;
  if (!names.length) return NO_REFS;
  if (!names.some((key) => block.refs.get(key) !== refs.get(key))) return block.refs;
  const used = new Map<string, string>();
  for (const key of names) {
    const url = refs.get(key);
    if (url !== undefined) used.set(key, url);
  }
  return used.size ? used : NO_REFS;
}

function resolve(parts: Part[], refs: Refs, state: State | undefined, start: number) {
  for (let index = start; index < parts.length; index++) {
    const now = parts[index]!;
    if (now === state?.parts[index] && (refs === state.refs || !now.named)) continue;
    let changed: Entry[] | undefined;
    now.entries.forEach((found, at) => {
      const { block } = found;
      if (!("refs" in block)) return;
      const used = usedRefs(block, found.names, refs);
      if (block.refs === used) return;
      changed ??= now.entries.slice();
      changed[at] = { ...found, block: { ...block, refs: used } };
    });
    if (changed) parts[index] = { ...now, entries: changed };
  }
}

/** The blocks of the parts. Those of the parts that stayed are copied as they are, without a look at them. */
function blocksOf(parts: Part[], state: State | undefined, old: Reading | undefined, start: number) {
  while (start < parts.length && parts[start] === state?.parts[start]) start++;
  // Rows lengthen the table of the part before them.
  while (start > 0 && (parts[start]?.piece.kind === "rows" || state?.parts[start]?.piece.kind === "rows")) start--;
  const ends = state?.ends.slice(0, start) ?? [];
  const stayed = ends.at(-1) ?? 0;
  const blocks = old?.blocks.slice(0, stayed) ?? [];
  for (let index = start; index < parts.length; index++) {
    const now = parts[index] as Part;
    const base = now.piece.kind === "rows" ? (parts[index - 1] as Part).entries.at(-1)?.block : undefined;
    // Where the grammar read no table before them (they stand in raw HTML, say), the rows are shown as text.
    if (now.piece.kind === "rows" && base?.kind === "table") {
      blocks.pop();
      const rest = { text: now.source, count: now.piece.count };
      const shown = now.table?.base === base && now.table.shown.kind === "table" ? now.table.shown : undefined;
      now.table = { base, shown: shown && shown.rest?.text === rest.text ? shown : { ...base, rest } };
      blocks.push(now.table.shown);
    } else for (const { block } of now.entries) blocks.push(block);
    ends.push(blocks.length);
  }
  return { blocks, ends, stayed };
}

/** Groups the blocks from where they changed. Up to 40 plain nodes are drawn together, any other block alone. */
function chunksOf(blocks: Block[], stayed: number, state: State | undefined, old: Reading | undefined) {
  const before = old?.chunks ?? [];
  let count = before.length;
  while (count > 0) {
    const end = state?.chunkEnds[count - 1] as number;
    const last = before[count - 1] as readonly Block[];
    // A chunk of nodes with room left takes what comes after it.
    if (end < stayed || (end === stayed && !(last[0]?.kind === "node" && last.length < GROUP))) break;
    count--;
  }
  const chunks = before.slice(0, count);
  const chunkEnds = state?.chunkEnds.slice(0, count) ?? [];
  let at = chunkEnds.at(-1) ?? 0;
  while (at < blocks.length) {
    let end = at + 1;
    if (blocks[at]?.kind === "node") while (end - at < GROUP && blocks[end]?.kind === "node") end++;
    const chunk = blocks.slice(at, end);
    const last = before[chunks.length];
    const same = last?.length === chunk.length && chunk.every((block, i) => block === last[i]);
    chunks.push(same ? last : chunk);
    chunkEnds.push(end);
    at = end;
  }
  return { chunks, chunkEnds };
}

/** Scheduling, cutting and parsing all use the same verified prefix. */
export function prepareReading(text: string, open: boolean, before?: Reading, long?: number) {
  const cut = prepareCut(text, before && kept.get(before)?.cut, long);
  const old = cut.old && before;
  const steps = () => parse(text, open, cut.steps(), old);
  return { text, open, old, steps, read: () => finish(steps()) };
}

function* parse(text: string, open: boolean, cut: Generator<void, Cut>, old?: Reading): Generator<void, Reading> {
  const state = old && kept.get(old);
  const pieces = yield* cut;
  // A final fence can already be complete but still be the held end of an open answer.
  const finished = state ? Math.min(finishedPieces(state.cut), Math.max(0, state.parts.length - 1)) : 0;
  const known = new Map(state?.parts.slice(finished).map((found) => [found.piece.from, found]));
  const parts = state?.parts.slice(0, finished) ?? [];
  for (let index = finished; index < pieces.pieces.length; index++) {
    const piece = pieces.pieces[index]!;
    const held = open && index === pieces.pieces.length - 1;
    const found = known.get(piece.from);
    const prior = found?.piece.kind === piece.kind ? found : undefined;
    let now: Part;
    if (prior && prior.piece === piece && prior.held === held) now = prior;
    else if (piece.kind === "markdown") now = yield* markdown(piece, text, held, prior);
    else if (piece.kind === "code") now = code(piece, text, held, prior);
    else if (piece.kind === "plain") now = plain(piece, text, prior);
    // Its own blocks are text, shown only when what stands before it is no table.
    else now = { ...plain(piece, text, prior), source: own(text.slice(piece.from, piece.to)), table: prior?.table };
    parts.push(now);
    yield;
  }

  const refs = refsOf(parts, state, finished);
  // A late definition can affect links even in the very first piece.
  const start = refs === state?.refs ? finished : 0;
  resolve(parts, refs, state, start);
  const { blocks, ends, stayed } = blocksOf(parts, state, old, start);
  const { chunks, chunkEnds } = chunksOf(blocks, stayed, state, old);
  const reading = { text, blocks, chunks };
  kept.set(reading, { cut: pieces, parts, ends, chunkEnds, refs });
  return reading;
}

function finish(steps: Generator<void, Reading>): Reading {
  let step = steps.next();
  while (!step.done) step = steps.next();
  return step.value;
}

export function* readSlowly(text: string, open: boolean, before?: Reading, long?: number): Generator<void, Reading> {
  return yield* prepareReading(text, open, before, long).steps();
}

export function read(text: string, open: boolean, before?: Reading, long?: number): Reading {
  return prepareReading(text, open, before, long).read();
}
