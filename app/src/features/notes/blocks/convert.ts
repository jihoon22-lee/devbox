/** Changing the kind of a block. Only marks are put in and taken out. */
import type { EditorState, Text } from "@codemirror/state";
import { gapEnd } from "../editor/touch";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { counts, type Edit, markBehind, markOf, numberedFrom, remarked } from "./items";
import { fixed } from "./move";
import { checked, firstOf, held, type Planned } from "./plan";
import { bareLines, entriesOf, entriesWith, reads, type Shape, titleOf } from "./shape";
import { inside, siblings, span, type Unit } from "./unit";

export type BlockKind =
  | "text"
  | "h1"
  | "h2"
  | "h3"
  | "h4"
  | "h5"
  | "h6"
  | "bullet"
  | "number"
  | "task"
  | "quote"
  | "callout"
  | "code";
const HEADINGS: BlockKind[] = ["h1", "h2", "h3", "h4", "h5", "h6"];
const ITEMS: BlockKind[] = ["bullet", "number", "task"];
const PLAIN: BlockKind[] = ["text", ...HEADINGS, ...ITEMS, "quote", "callout"];

const BOX = /^\[[ xX]\](?:[ \t]+|$)/;
/** The box of a task. With nothing behind it `[ ]` is the text of an item that has no box. */
const boxOf = (now: BlockKind, text: string) => (now === "task" && BOX.exec(text)?.[0]) || "";
const QUOTE = /^[ \t]*>[ \t]?/;

/** Whether there is nothing but pictures in a text. */
function pictured(doc: Text, node: SyntaxNode): boolean {
  let [at, words] = [node.from, ""];
  for (const { from, to } of node.getChildren("Image")) {
    words += doc.sliceString(at, from);
    at = to;
  }
  return at > node.from && !(words + doc.sliceString(at, node.to)).trim();
}

/** What a block is, when it can be anything else, and what that can be as far as it is known without the parser. */
function choices(
  { doc }: EditorState,
  { node, item, kind, from, to }: Unit,
): { now: BlockKind; to: BlockKind[] } | null {
  const line = doc.lineAt(from);
  const single = line.to === to;
  const blocks = node ? inside(node) : [];
  if (item) {
    const task = blocks[0]?.name === "Task";
    const now = task ? "task" : node?.parent?.name === "OrderedList" ? "number" : "bullet";
    const alone = single && blocks.length === 1 && /^(?:Paragraph|Task)$/.test(blocks[0]?.name ?? "");
    return { now, to: alone && node?.parent?.parent?.type.isTop ? PLAIN : ITEMS };
  }
  if (kind.startsWith("ATXHeading")) return { now: `h${kind.at(-1)}` as BlockKind, to: PLAIN };
  if (kind === "Blockquote") {
    const plain = blocks.length === 1 && blocks[0]?.name === "Paragraph";
    return plain && !/^\[![^\]\s]+\]/.test(line.text.replace(QUOTE, "")) ? { now: "quote", to: ["text"] } : null;
  }
  if (kind !== "Paragraph" || (node && pictured(doc, node))) return null;
  return { now: "text", to: [...PLAIN, "code" as const].filter((kind) => single || !HEADINGS.includes(kind)) };
}

/** The items right before and behind a block, also those of a list next to its own. */
export function beside({ doc }: EditorState, unit: Unit, all: Unit[]): { before?: Unit; after?: Unit } {
  const at = all.findIndex(({ from }) => from === unit.from);
  const node = unit.item ? unit.node?.parent : unit.node;
  const items = (list: Unit["node"] | undefined) =>
    list?.name.endsWith("List") ? inside(list).map((item) => span(doc, item, true)) : [];
  return {
    before: all[at - 1] ?? items(node?.prevSibling).at(-1),
    after: all[at + 1] ?? items(node?.nextSibling)[0],
  };
}

/** What a block is to begin with as an item: its own mark when that is of the right kind already. */
function markFor(state: EditorState, unit: Unit, ordered: boolean, near: ReturnType<typeof beside>): string {
  const own = unit.item ? markOf(state.doc, unit) : null;
  if (own && (own.number !== undefined) === ordered) return own.text;
  const [before, after] = [near.before, near.after].map((item) => (item ? markOf(state.doc, item) : null));
  if (ordered) return near.before && before?.number !== undefined ? markBehind(state, near.before) : "1.";
  return [before, after].find((mark) => mark && mark.number === undefined)?.text ?? "-";
}

/** The numbers behind a block that has come into a list or left one, where they count. */
function renumbered(state: EditorState, unit: Unit, mark: string, all: Unit[], after?: Unit): Edit[] {
  const { doc } = state;
  const at = all.findIndex(({ from }) => from === unit.from);
  const [was, now] = [unit.item && markOf(doc, unit)?.number !== undefined, /^\d/.test(mark)];
  if (was && !now) return counts(doc, all) ? numberedFrom(doc, all.slice(at + 1), 1) : [];
  if (was || !now || !after || all[at + 1]) return [];
  const list = siblings(state, after);
  return counts(doc, list) ? numberedFrom(doc, list, Number.parseInt(mark, 10) + 1) : [];
}

/** An item becomes one of another kind, and keeps what is under it. */
function asItem(state: EditorState, unit: Unit, now: BlockKind, to: BlockKind): Planned {
  const { doc } = state;
  const own = markOf(doc, unit);
  if (!own) return { refused: "differs" };
  const all = siblings(state, unit);
  const near = beside(state, unit, all);
  const mark = markFor(state, unit, to === "number", near);
  const line = doc.lineAt(unit.from);
  const end = own.lead.length + own.text.length;
  const text = gapEnd(line.text, end);
  const box = boxOf(now, line.text.slice(text));
  const edits = [...remarked(doc, unit, mark), ...renumbered(state, unit, mark, all, near.after)];
  const [from, put] = [line.from + text, text > end ? "[ ] " : " [ ] "];
  if (to === "task" ? !box : box) edits.push({ from, to: from + box.length, insert: to === "task" ? put : "" });
  const right = (before: string, after: string, start: number) =>
    reads(
      after,
      entriesWith(before, unit.from - start, true, ([first, ...under]) => {
        const [depth = 0, , blocks = "[]"] = first ?? [];
        const [text = ["Paragraph", ""], ...others] = JSON.parse(blocks) as Shape[];
        const full = typeof text[1] === "string" ? text[1] : "";
        const words = full.slice(boxOf(now, full).length);
        // Only text can have a box in front of it.
        if (!/^(?:Paragraph|Task)$/.test(text[0])) others.unshift(text);
        else if (to === "task") others.unshift(["Task", bareLines(`[ ] ${words}`)]);
        else if (words) others.unshift(["Paragraph", words]);
        return [[depth, to === "number" ? "1" : "-", JSON.stringify(others)], ...under];
      }),
    );
  const set = state.changes(edits);
  // The cursor of an item without a text goes behind its box.
  const { anchor, head } = state.selection.main;
  const selection = { anchor: set.mapPos(anchor, 1), head: set.mapPos(head, 1) };
  return checked(state, set, "input.block.convert", right, selection);
}

/** A line of a block without the marks of its kind: how much goes at its start, and where its text ends. */
function stripped(line: string, now: BlockKind, unit: Unit): { open: number; end: number } {
  if (now === "text") return { open: 0, end: line.length };
  if (now === "quote") return { open: QUOTE.exec(line)?.[0].length ?? 0, end: line.length };
  if (unit.item) {
    const mark = /^[ \t]*(?:[-*+]|\d+[.)])/.exec(line)?.[0].length ?? 0;
    const text = gapEnd(line, mark);
    return { open: text + boxOf(now, line.slice(text)).length, end: line.length };
  }
  const open = /^[ \t]*#+[ \t]*/.exec(line)?.[0].length ?? 0;
  const end = open + titleOf(line.trimStart()).length;
  // The blanks at the end stay, the `#`s there go with them.
  return { open, end: line.slice(end).includes("#") ? end : line.length };
}

/** A block of text becomes any other one. */
function asText(state: EditorState, unit: Unit, now: BlockKind, to: BlockKind): Planned {
  const { doc } = state;
  const all = unit.item ? siblings(state, unit) : [];
  const near = beside(state, unit, all);
  const mark = ITEMS.includes(to) ? markFor(state, unit, to === "number", near) : "";
  const box = to === "task" ? "[ ] " : "";
  const level = HEADINGS.indexOf(to) + 1;
  let [first, further] = ["", ""];
  if (mark) [first, further] = [`${mark} ${box}`, " ".repeat(mark.length + 1)];
  else if (level) first = `${"#".repeat(level)} `;
  else if (to === "quote" || to === "callout") [first, further] = [to === "quote" ? "> " : "> [!NOTE]\n> ", "> "];

  const edits: Edit[] = [];
  const texts: string[] = [];
  for (let at = unit.from; at <= unit.to; ) {
    const line = doc.lineAt(at);
    at = line.to + 1;
    const { open, end } = stripped(line.text, now, unit);
    const insert = texts.length ? further : first;
    if (open || insert) edits.push({ from: line.from, to: line.from + open, insert });
    if (end < line.length) edits.push({ from: line.from + end, to: line.to, insert: "" });
    texts.push(line.text.slice(open, end));
  }
  const text = bareLines(texts.join("\n"));
  let want: Shape = ["Paragraph", text];
  if (level) want = [`ATXHeading${level}`, text];
  else if (mark)
    want = [to === "number" ? "OrderedList" : "BulletList", ["ListItem", box ? ["Task", box + text] : want]];
  else if (to === "quote") want = ["Blockquote", want];
  else if (to === "callout") want = ["Blockquote", ["Paragraph", `[!NOTE]\n${text}`]];
  else if (to === "code") {
    const ticks = Math.max(2, ...[...text.matchAll(/`+/g)].map(([run]) => run.length));
    const fence = "`".repeat(ticks + 1);
    edits.push(
      { from: unit.from, to: unit.from, insert: `${fence}\n` },
      { from: unit.to, to: unit.to, insert: `\n${fence}` },
    );
    want = ["FencedCode", `${fence}\n${texts.join("\n")}\n${fence}`];
  }

  edits.push(...renumbered(state, unit, mark, all, near.after));
  const right = (before: string, after: string, from: number) =>
    reads(
      after,
      entriesWith(before, unit.from - from, unit.item, () => entriesOf(want)),
    );
  const plan = (edits: Edit[]) => () => {
    const set = state.changes(edits);
    return checked(state, set, "input.block.convert", right, held(state, set));
  };
  const blank = (at: number): Edit => ({ from: at, to: at, insert: "\n" });
  const wide: Edit[] = [];
  const [above, below] = [doc.lineAt(Math.max(0, unit.from - 1)), doc.lineAt(Math.min(doc.length, unit.to + 1))];
  if (unit.from > frontEnd(doc) && above.text.trim()) wide.push(blank(above.to));
  if (below.from > unit.to && below.text.trim()) wide.push(blank(unit.to));
  return firstOf([plan(edits), ...(wide.length ? [plan([...edits, ...wide])] : [])]);
}

export function convert(state: EditorState, unit: Unit, to: BlockKind): Planned {
  const why = fixed(unit);
  if (why) return { refused: why };
  const able = choices(state, unit);
  if (able?.now === to) return { refused: "still" };
  if (!able?.to.includes(to)) return { refused: "differs" };
  return unit.item && ITEMS.includes(to) ? asItem(state, unit, able.now, to) : asText(state, unit, able.now, to);
}

/** The kinds a block can be changed to, in the order of the menu. */
export function kindsFor(state: EditorState, unit: Unit): BlockKind[] {
  const able = choices(state, unit);
  // All headings go or none does.
  let heading: boolean | undefined;
  return (able?.to ?? []).filter((kind) => {
    const level = HEADINGS.includes(kind);
    const goes = level && heading !== undefined && kind !== able?.now ? heading : "spec" in convert(state, unit, kind);
    if (level && kind !== able?.now) heading = goes;
    return goes;
  });
}
