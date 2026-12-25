/** Putting a new block into a note, only where it reads as that block and all the rest reads as before. */
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { ChangeSet, type ChangeSpec, type EditorState, type Text } from "@codemirror/state";
import { bodyStart } from "../editor/front";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { beside } from "./convert";
import { type BlockEntry, blockEntries } from "./entries";
import { counts, type Edit, markOf, numbered, numberedFrom, remarked } from "./items";
import { leadOf } from "./level";
import { fixed } from "./move";
import { checked, type Refusal } from "./plan";
import { alike, CODE, clashes, joined, type Shape, shape } from "./shape";
import { inSummary } from "./summary";
import { around, siblings, span, type Unit, unitAt } from "./unit";

/** `/` and a word that the block replaces, a blank line, or right below a block. */
export type Spot = { at: "slash" | "line"; from: number; to: number } | { at: "below"; unit: Unit };

export interface Placed {
  changes: ChangeSpec;
  cursor: number;
  /** Where the block begins. */
  start: number;
  /** Whether it is in no other block. */
  top: boolean;
}

const START = /^(?:[ \t]+|>|[-*+](?=[ \t])|\d{1,9}[.)](?=[ \t]))/;
/** What stands in front of the further lines of a block that begins behind `before`; null behind a text or a box. */
export function lead(before: string): string | null {
  let [rest, made] = [before, ""];
  for (let mark = START.exec(rest)?.[0]; mark; mark = START.exec(rest)?.[0]) {
    rest = rest.slice(mark.length);
    // The blank behind a `>` is its own, so one more is needed in the place of a mark right behind it.
    if (mark === ">") made += /^[-*+\d]/.test(rest) ? "> " : ">";
    else made += mark.trim() ? " ".repeat(mark.length) : mark;
  }
  return rest ? null : made;
}

/** A letter that no note has: the text that stands in the place of the block. */
const HERE = "\u{f0000}";
const LETTER = "글";
const isHere = (part: string | Shape) => part[0] === "Paragraph" && part[1] === HERE;

/** The lines around the place, and what the note reads as with a text by itself there. */
export interface Ground {
  above: string;
  before: string;
  below: string;
  next: string;
  read: Shape;
  clashes: number;
}

/** Null where no block can begin. `before` is what stands in front of it on its line, `below` begins behind it. */
export function groundOf(above: string, before: string, below: string): Ground | null {
  const next = lead(before);
  if (next === null || /^[^\n]*\S/.test(below)) return null;
  const blank = next.trimEnd();
  const text = `${above}${canPart(before) ? `${blank}\n` : ""}${before}${HERE}\n${blank}${below}`;
  const read = joined(shape(text));
  const has = (part: string | Shape): boolean => typeof part !== "string" && (isHere(part) || part.some(has));
  return has(read) ? { above, before, below, next, read, clashes: clashes(text) } : null;
}

/** Whether a blank line can come above: behind the mark of an item it would part the text from the mark. */
const canPart = (before: string) => !/[^ \t>]/.test(before);

/** With `by` in the place of the text. */
function swapped([name, ...parts]: Shape, by: Shape[]): Shape {
  const made: Shape = [name];
  for (const part of parts) {
    if (typeof part === "string") made.push(part);
    else made.push(...(isHere(part) ? by : [swapped(part, by)]));
  }
  return made;
}
/** Whether a note reads as wanted, where `*` is anything. */
function like([name, ...wanted]: Shape, [other, ...got]: Shape): boolean {
  if (name !== other) return false;
  if (wanted[0] === "*") return true;
  return (
    wanted.length === got.length &&
    wanted.every((part, index) => {
      const own = got[index];
      return typeof part === "string" || typeof own !== "object" ? part === own : like(part, own);
    })
  );
}

/** What the block reads as with a letter in it: whatever that is, nothing around it may have come into it. */
function seesTyped({ id, sees }: BlockEntry): Shape[] {
  if (!sees) return [["Paragraph", LETTER]];
  if (id === "rule") return [sees, ["Paragraph", LETTER]];
  const [name] = sees;
  return [name.endsWith("List") ? [name, ["ListItem", "*"]] : [name, "*"]];
}

/** Whether there is a blank line above the block, and one below it. */
type Gaps = readonly [above: boolean, below: boolean];
const NONE: Gaps = [false, false];
const ABOVE: Gaps = [true, false];
const BELOW: Gaps = [false, true];
const BOTH: Gaps = [true, true];

/** The block with its blank lines. `over` is the line above that of the place, `put` comes into the place itself. */
function written({ above, before, below, next }: Ground, { lines, at, also }: BlockEntry, [gap, under]: Gaps) {
  const over = gap ? `${before.trim() && before}\n` : "";
  const put = lines.join(`\n${next}`) + (under ? `\n${next.trimEnd()}` : "");
  const start = above.length + over.length + before.length;
  const place = ([line, column]: readonly [number, number]) =>
    lines.slice(0, line).reduce((sum, { length }) => sum + length + 1 + next.length, 0) + column;
  return { over, put, start, text: `${above}${over}${before}${put}${below}`, at: place(at), also: also && place(also) };
}
type Written = ReturnType<typeof written>;

/** The first way of `tries` to put the block in that changes nothing else, as it is and when it is typed into. */
export function fitting(
  ground: Ground,
  entry: BlockEntry,
  tries: readonly Gaps[],
  allowed: (made: Written) => boolean,
): Written | null {
  if (entry.id === "database" && !ground.read.some(isHere)) return null;
  const wanted = joined(swapped(ground.read, entry.sees ? [entry.sees] : []));
  const wantedTyped = joined(swapped(ground.read, seesTyped(entry)));
  for (const gaps of tries) {
    if (gaps[0] && !canPart(ground.before)) continue;
    const made = written(ground, entry, gaps);
    const { text, start, at, also } = made;
    const reads = (wanted: Shape, text: string, spared?: number) =>
      like(wanted, joined(shape(text))) && clashes(text, spared) <= ground.clashes;
    const typed = (at: number) => `${text.slice(0, start + at)}${LETTER}${text.slice(start + at)}`;
    const good =
      reads(wanted, text, start - ground.before.length) &&
      [at, ...(also === undefined ? [] : [also])].every((at) => reads(wantedTyped, typed(at)));
    if (good && allowed(made)) return made;
  }
  return null;
}

/** Longer blocks than this are read without their middle. */
const LONG = 4096;
const CAN_CUT = /^(?:Paragraph|LinkReference|Table)$/;
/** The first and the last three lines of a text. */
function ends(doc: Text, from: number, to: number): string {
  const first = doc.lineAt(from).number;
  const last = doc.lineAt(to).number;
  if (last - first < 6) return doc.sliceString(from, to);
  return `${doc.sliceString(from, doc.line(first + 2).to)}\n${doc.sliceString(doc.line(last - 2).from, to)}`;
}

/** The lines above and below those of the place, as far as two blocks on either side. */
function near(state: EditorState, from: number, to: number, wait?: number): [above: string, below: string] | "unread" {
  const { doc } = state;
  const units = around(state, from, to, 2, wait);
  if (units === "unread") return units;
  /** From `start` to `end` without the middle of the long blocks between them. */
  const read = (start: number, end: number) => {
    let [text, at] = ["", start];
    for (const unit of units) {
      const [first, last] = [Math.max(unit.from, start), Math.min(unit.to, end)];
      if (last - first <= LONG || !(CODE.test(unit.kind) || CAN_CUT.test(unit.kind))) continue;
      text += doc.sliceString(at, first) + ends(doc, first, last);
      at = last;
    }
    return text + doc.sliceString(at, end);
  };
  return [read(Math.min(from, units[0]?.from ?? from), from), read(to, Math.max(to, units.at(-1)?.to ?? to))];
}

/** Where a spot is: the line, what stands in front of the block on it, and the text that goes. */
function placeOf({ doc }: EditorState, spot: Spot): { line: number; before: string; from: number; to: number } {
  if (spot.at === "below") {
    const { unit } = spot;
    return { line: unit.to, before: unit.item ? leadOf(doc, unit) : "", from: unit.to, to: unit.to };
  }
  const line = doc.lineAt(spot.from).from;
  return { line, before: doc.sliceString(line, spot.from), from: spot.from, to: spot.to };
}

function groundAt(state: EditorState, spot: Spot, wait?: number): Ground | Refusal | null {
  const { line, before, from, to } = placeOf(state, spot);
  if (from < bodyStart(state) || (spot.at === "below" && !spot.unit.node)) return "front";
  // Below a block there is no line yet.
  const own = spot.at === "below" ? "\n" : "";
  if (inSummary(state, from)) return "summary";
  const read = near(state, line, to, wait);
  if (read === "unread") return read;
  return groundOf(read[0] + own, before, read[1]);
}

const ITEMS: ReadonlySet<string> = new Set(["bullet", "number", "task"]);

function fit(
  state: EditorState,
  spot: Spot,
  entry: BlockEntry,
  ground: Ground,
): { set: ChangeSet; made: Written } | null {
  const { doc } = state;
  const { line, before, from, to } = placeOf(state, spot);
  const change = ({ over, put }: Written) =>
    state.changes(
      spot.at === "below"
        ? { from, insert: `\n${over}${before}${put}` }
        : [
            { from: line, insert: over },
            { from, to, insert: put },
          ],
    );
  // By itself right below a block, unless it goes on with the list of it.
  const loose = spot.at === "below" && !(spot.unit.item && ITEMS.has(entry.id));
  const body = bodyStart(state);
  const made = fitting(ground, entry, loose ? [ABOVE, BOTH, NONE, BELOW] : [NONE, ABOVE, BELOW, BOTH], (made) => {
    // Only a bare rule can introduce a delimiter. Below an unclosed opener it would always close it.
    if (body || entry.id !== "rule" || before) return true;
    if (line > 0 || spot.at === "below") return doc.line(1).text !== "---";
    return frontEnd(change(made).apply(doc)) === 0;
  });
  return made && { set: change(made), made };
}

/** The mark that a new item gets among those it has come to, and the numbers behind it. */
function marks(state: EditorState, at: number): Edit[] {
  const { doc } = state;
  const unit = unitAt(state, at);
  if (!unit || unit === "unread") return [];
  let node: SyntaxNode | null = unit.node?.resolveInner(at, 1) ?? null;
  while (node && node.name !== "ListItem") node = node.parent;
  const own = node && span(doc, node, true);
  const mark = own && markOf(doc, own);
  if (!own || !mark) return [];
  const { before, after } = beside(state, own, siblings(state, own));
  if (mark.number === undefined) {
    const others = [before, after].map((item) => item && markOf(doc, item));
    const other = others.find((other) => other && other.number === undefined);
    return other ? remarked(doc, own, other.text) : [];
  }
  const counted = (item?: Unit) => (item && markOf(doc, item)?.number !== undefined ? siblings(state, item) : []);
  const above = counted(before).filter(({ from }) => from < own.from);
  const behind = counted(after).filter(({ from }) => from > own.from);
  const [last, first] = [above.at(-1), behind[0]].map((item) => item && markOf(doc, item));
  const one = last ?? first;
  if (!one) return [];
  // Those of `1. 1. 1.` are all the same.
  const same = above.length > 1 ? markOf(doc, above.at(-2) as Unit) : first;
  const next = Number(one.number) + (last && same?.number !== last.number ? 1 : 0);
  return [
    ...remarked(doc, own, numbered(one, next)),
    ...(counts(doc, [...above, ...behind]) ? numberedFrom(doc, behind, next + 1) : []),
  ];
}

/** Only top-level fences count. Do not assume the unparsed tail is free. */
function databaseAllowed(state: EditorState, spot: Spot, ground: Ground, wait = 200) {
  if (!ground.read.some(isHere) || (spot.at === "below" && spot.unit.item)) return false;
  const tree = ensureSyntaxTree(state, state.doc.length, wait) ?? syntaxTree(state);
  if (tree.length < state.doc.length) return false;
  const start = bodyStart(state);
  for (const node of tree.topNode.getChildren("FencedCode")) {
    if (node.from < start) continue;
    const info = node.getChild("CodeInfo");
    if (info && /^devbox-db(?:\s|$)/.test(state.sliceDoc(info.from, Math.min(info.to, info.from + 10)))) return false;
  }
  return true;
}

/** The block at the spot with its blank lines, where it can stand there; the cursor goes to where one types on. */
export function place(state: EditorState, spot: Spot, entry: BlockEntry): Placed | null {
  const ground = groundAt(state, spot);
  if (!ground || typeof ground === "string") return null;
  if (entry.id === "database" && !databaseAllowed(state, spot, ground)) return null;
  const found = fit(state, spot, entry, ground);
  if (!found) return null;
  const { made } = found;
  let set = found.set;
  if (
    entry.id === "database" &&
    state.doc.lineAt(placeOf(state, spot).to).to === state.doc.length &&
    !made.put.endsWith("\n")
  ) {
    set = set.compose(ChangeSet.of({ from: set.newLength, insert: "\n" }, set.newLength));
  }
  const { before, from } = placeOf(state, spot);
  const start = spot.at === "below" ? from + 1 + made.over.length + before.length : from + made.over.length;
  const placed: Placed = { changes: set, start, cursor: start + made.at, top: ground.read.some(isHere) };
  if (!ITEMS.has(entry.id)) return placed;
  const mid = state.update({ changes: set, filter: false }).state;
  const same = (was: string, now: string) => alike(shape(was), shape(now));
  const planned = checked(mid, marks(mid, start), "input.block", same, undefined, mid.doc.lineAt(start).from);
  // It may keep the mark it has, too.
  if ("refused" in planned || !planned.spec.changes) return placed;
  const more = mid.changes(planned.spec.changes);
  return { ...placed, changes: set.compose(more), cursor: more.mapPos(placed.cursor, 1) };
}

/** The ids of the blocks that can stand at the spot. Blocks that read as the same are looked at once. */
export function insertable(state: EditorState, spot: Spot, wait?: number): ReadonlySet<string> {
  const ground = groundAt(state, spot, wait);
  if (!ground || typeof ground === "string") return new Set();
  const seen = new Map<string, boolean>();
  const can = (entry: BlockEntry) => {
    if (entry.id === "database" && !databaseAllowed(state, spot, ground, wait)) return false;
    const kind = JSON.stringify(entry.sees).replace(/Heading\d/, "");
    const known = seen.get(kind) ?? !!fit(state, spot, entry, ground);
    seen.set(kind, known);
    return known;
  };
  return new Set(blockEntries.filter(can).map(({ id }) => id));
}

/** Why no block can stand at a spot. */
export function whyNone(state: EditorState, spot: Spot): Refusal {
  const ground = groundAt(state, spot);
  if (typeof ground === "string") return ground;
  const units = spot.at === "below" ? [spot.unit] : around(state, spot.from, spot.to, 0);
  if (units === "unread") return units;
  return units.map(fixed).find(Boolean) ?? "differs";
}
