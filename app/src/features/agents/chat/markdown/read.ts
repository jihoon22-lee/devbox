// Turns an answer into the blocks to draw, parsing again only what a growing text changed.
import { type SyntaxNode, type Tree, TreeFragment } from "@lezer/common";
import { type Cut, cut, type Piece, source } from "./cut";
import { hold } from "./hold";
import { parser } from "./parser";

/** The names of reference links (lower case, single spaces) and their addresses. */
export type Refs = ReadonlyMap<string, string>;

export type Block =
  | { kind: "node"; key: string; text: string; node: SyntaxNode; refs: Refs }
  | { kind: "items"; key: string; text: string; list: SyntaxNode; items: SyntaxNode[]; refs: Refs; first: boolean }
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
  /** For rows: the table they lengthen, as it is shown. */
  table?: { base: Block; shown: Block };
}

const kept = new WeakMap<Reading, { cut: Cut; parts: Map<number, Part>; refs: Refs }>();

const isList = (node: SyntaxNode) => node.name === "BulletList" || node.name === "OrderedList";
const name = (label: string) => label.replace(/\s+/g, " ").trim().toLowerCase();

function looksUp(entry: Entry, tree: Tree, text: string) {
  if (!text.slice(entry.from, entry.to).includes("[")) return;
  tree.iterate({
    from: entry.from,
    to: entry.to,
    enter(ref) {
      if (ref.from < entry.from || ref.to > entry.to) return;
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
        if (node.getChild("URL")) return;
        const label = node.getChild("LinkLabel");
        const [open, close] = node.getChildren("LinkMark");
        const own = label && label.to - label.from > 2 ? text.slice(label.from + 1, label.to - 1) : null;
        if (own !== null) entry.names.push(name(own));
        else if (open && close) entry.names.push(name(text.slice(open.to, close.from)));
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
  if (held) content = hold(content);
  if (prior?.source === content) return { ...prior, piece, held };

  const changed = prior ? sameUpTo(prior.source, content) : 0;
  const safe = lineBefore(content, changed);
  const fragments =
    prior?.tree &&
    TreeFragment.applyChanges(TreeFragment.addTree(prior.tree), [
      { fromA: safe, toA: prior.source.length, fromB: safe, toB: content.length },
    ]);
  const parse = parser.startParse(content, fragments);
  let tree = parse.advance();
  for (; !tree; tree = parse.advance()) yield;

  const old = prior?.entries ?? [];
  let count = 0;
  while (count < old.length && (old[count] as Entry).to < safe) count++;
  // The last of them may still go on after a blank line, and a short group of items would stay short.
  count = Math.max(0, count - 1);
  const short = ({ block }: Entry) => block.kind === "items" && block.items.length < GROUP;
  while (count > 0 && short(old[count - 1] as Entry)) count--;
  let entries = old.slice(0, count);
  const changing = new Map(old.slice(count).map((entry) => [entry.from, entry]));

  const add = (from: number, to: number, make: () => Block) => {
    const block = make();
    const known = changing.get(from);
    if (known && known.to === to && to <= changed && sameKind(known.block, block)) entries.push(known);
    else {
      const entry: Entry = { block, from, to, names: [], defines: [] };
      looksUp(entry, tree, content);
      entries.push(entry);
    }
  };
  const key = (from: number) => String(piece.from + from);

  const last = entries.at(-1);
  let node = last ? tree.topNode.childAfter(last.to) : tree.topNode.firstChild;
  let inside: SyntaxNode | null = null;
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
      let items: SyntaxNode[] = [];
      for (let item = inside ?? list.firstChild; item; ) {
        if (item.name === "ListItem") items.push(item);
        item = item.nextSibling;
        if (items.length === GROUP || (!item && items.length)) {
          const group = items;
          const isFirst = first;
          const from = (group[0] as SyntaxNode).from;
          add(from, (group.at(-1) as SyntaxNode).to, () => ({
            kind: "items",
            key: key(from),
            text: content,
            list,
            items: group,
            refs: NO_REFS,
            first: isFirst,
          }));
          first = false;
          items = [];
          yield;
        }
      }
    } else {
      const block = list;
      add(block.from, block.to, () => ({
        kind: block.name === "Table" ? "table" : "node",
        key: key(block.from),
        text: content,
        node: block,
        refs: NO_REFS,
      }));
      if (entries.length % GROUP === 0) yield;
    }
  }
  return { piece, held, source: content, tree, entries };
}

function sameKind(a: Block, b: Block): boolean {
  if (a.kind === "items") return b.kind === "items" && a.first === b.first && a.items.length === b.items.length;
  if (a.kind === "node") return b.kind === "node" && a.node.name === b.node.name;
  return a.kind === b.kind;
}

const entry = (block: Block, from: number, to: number): Entry => ({ block, from, to, names: [], defines: [] });

function code(piece: Piece & { kind: "code" }, text: string, open: boolean, prior: Part | undefined): Part {
  let body = text.slice(piece.body, piece.bodyEnd);
  // A last line of fence marks is the closing fence being typed.
  if (open && !piece.closed && !text.endsWith("\n")) {
    const line = body.lastIndexOf("\n") + 1;
    if (/^ {0,3}(?:`+|~+)[ \t\r]*$/.test(body.slice(line))) body = body.slice(0, Math.max(0, line - 1));
  }
  const old = prior?.entries[0]?.block;
  const same = old?.kind === "code" && old.info === piece.info && old.closed === piece.closed && old.code === body;
  const block: Block = same
    ? old
    : { kind: "code", key: String(piece.from), info: piece.info, code: body, closed: piece.closed };
  return { piece, held: open, source: "", entries: [entry(block, piece.from, piece.to)] };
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
      old && old.to === to ? old : entry({ kind: "text", key: String(from), text: text.slice(from, to) }, from, to),
    );
    from = to;
  }
  return { piece, held: false, source: "", entries };
}

export function* readSlowly(text: string, open: boolean, before?: Reading): Generator<void, Reading> {
  const old = before && text.startsWith(before.text) ? before : undefined;
  const state = old && kept.get(old);
  const pieces = cut(text, state?.cut);
  const parts = new Map<number, Part>();
  const list: Part[] = [];
  for (const [index, piece] of pieces.pieces.entries()) {
    const held = open && index === pieces.pieces.length - 1;
    const found = state?.parts.get(piece.from);
    const prior = found?.piece.kind === piece.kind ? found : undefined;
    let part: Part;
    if (prior && prior.piece === piece && prior.held === held) part = prior;
    else if (piece.kind === "markdown") part = yield* markdown(piece, text, held, prior);
    else if (piece.kind === "code") part = code(piece, text, held, prior);
    else if (piece.kind === "plain") part = plain(piece, text, prior);
    else part = { piece, held: false, source: text.slice(piece.from, piece.to), entries: [], table: prior?.table };
    parts.set(piece.from, part);
    list.push(part);
    yield;
  }

  // The first definition of a name holds, across the pieces.
  let refs = new Map<string, string>();
  for (const part of list) {
    for (const { defines } of part.entries) for (const [key, url] of defines) if (!refs.has(key)) refs.set(key, url);
  }
  const known = state?.refs;
  if (known && known.size === refs.size && [...refs].every(([key, url]) => known.get(key) === url))
    refs = known as Map<string, string>;

  const blocks: Block[] = [];
  for (const part of list) {
    const { piece } = part;
    let changed: Entry[] | undefined;
    part.entries.forEach((found, index) => {
      let { block } = found;
      if (!("refs" in block)) return;
      // A block made just now has no map yet. An older one is new only if a name it looked up reads differently.
      if (block.refs === NO_REFS) block.refs = refs;
      else if (found.names.some((key) => (block as { refs: Refs }).refs.get(key) !== refs.get(key))) {
        block = { ...block, refs };
        changed ??= part.entries.slice();
        changed[index] = { ...found, block };
      }
    });
    if (changed) part.entries = changed;
    for (const { block } of part.entries) blocks.push(block);

    if (piece.kind !== "rows") continue;
    const base = blocks.pop() as Block & { kind: "table" };
    const rest = { text: part.source, count: piece.count };
    const shown = part.table?.base === base && part.table.shown.kind === "table" ? part.table.shown : undefined;
    const same = shown?.rest?.text === rest.text;
    part.table = { base, shown: same ? (shown as Block) : { ...base, rest } };
    blocks.push(part.table.shown);
  }

  const chunks: (readonly Block[])[] = [];
  let run: Block[] = [];
  const push = (chunk: Block[]) => {
    const last = old?.chunks[chunks.length];
    const same = last?.length === chunk.length && chunk.every((block, i) => block === last[i]);
    chunks.push(same ? last : chunk);
  };
  const flush = () => {
    if (run.length) push(run);
    run = [];
  };
  for (const block of blocks) {
    if (block.kind !== "node") {
      flush();
      push([block]);
    } else {
      run.push(block);
      if (run.length === GROUP) flush();
    }
  }
  flush();

  const reading = { text, blocks, chunks };
  kept.set(reading, { cut: pieces, parts, refs });
  return reading;
}

export function read(text: string, open: boolean, before?: Reading): Reading {
  const steps = readSlowly(text, open, before);
  let step = steps.next();
  while (!step.done) step = steps.next();
  return step.value;
}
