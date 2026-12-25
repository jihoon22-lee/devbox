/** What the parser makes of a text, to compare a note before and after a command. */
import { Text } from "@codemirror/state";
import { columnOf } from "../editor/touch";
import { noteParser, type SyntaxNode } from "../markdown/language";
import { blocksOf, inside, type Unit } from "./unit";

/** The name of a node with its text or the shapes in it, without the marks, numbers and indentation. */
export type Shape = [name: string, ...(string | Shape)[]];

const LIST = /^(?:Bullet|Ordered)List/;
const HOLDS = /^(?:BulletList|OrderedList|ListItem|Blockquote)$/;
/** Blocks whose blanks are a part of their text. */
export const CODE = /^(?:FencedCode|CodeBlock|HTMLBlock|CommentBlock|ProcessingInstructionBlock)$/;
const LOOSE = "~loose";

/** The last texts that were read. A command asks more than once for one, and reads two places twice. */
const known: { text: string; units: Unit[]; shape?: Shape }[] = [];
function parsed(text: string) {
  const at = known.findIndex((one) => one.text === text);
  const [found] = at < 0 ? [] : known.splice(at, 1);
  const one = found ?? {
    text,
    units: [...blocksOf(Text.of(text.split("\n")), noteParser.parse(text).topNode.firstChild)],
  };
  known.unshift(one);
  known.length = Math.min(known.length, 4);
  return one;
}

const lineStart = (text: string, at: number) => (at ? text.lastIndexOf("\n", at - 1) + 1 : 0);
const lineEnd = (text: string, at: number) => (text.indexOf("\n", at) + 1 || text.length + 1) - 1;
/** Whether the line above that of `at` is blank, in a quote but for its marks. */
function isApart(text: string, at: number): boolean {
  const end = lineStart(text, at) - 1;
  return end >= 0 && /^[ \t>]*$/.test(text.slice(lineStart(text, end), end));
}
const isBlank = (char: string | undefined) => char === " " || char === "\t";

/** Without the blanks around it. No pattern: one looks from each blank of a long run to the end of it. */
function bare(line: string): string {
  let [from, to] = [0, line.length];
  while (isBlank(line[from])) from++;
  while (to > from && isBlank(line[to - 1])) to--;
  return line.slice(from, to);
}
export const bareLines = (text: string) => text.split("\n").map(bare).join("\n");

/** The text of a `#` heading. */
export function titleOf(line: string): string {
  const title = bare(line.replace(/^#+/, ""));
  let end = title.length;
  while (title[end - 1] === "#") end--;
  return !end || isBlank(title[end - 1]) ? bare(title.slice(0, end)) : title;
}

/** Without the marks of the `quotes` a line is in. */
function unquoted(line: string, quotes: number): string {
  let rest = line;
  for (let left = quotes; left; left--) rest = rest.replace(/^[ \t]*>/, "");
  return rest;
}

/** Without the blanks of the first `columns`; what is left of a tab becomes blanks. */
export function dedented(line: string, columns: number): string {
  let at = 0;
  while (isBlank(line[at]) && columnOf(line, at) < columns) at++;
  return " ".repeat(Math.max(0, columnOf(line, at) - columns)) + line.slice(at);
}

function own(text: string, { name, from, to }: SyntaxNode, quotes: number): string {
  const [first = "", ...rest] = text.slice(from, to).replace(/\n$/, "").split("\n");
  if (CODE.test(name)) {
    const before = text.slice(lineStart(text, from), from);
    const prefix = quotes ? before.slice(before.lastIndexOf(">") + 1) : before;
    const columns = columnOf(prefix, prefix.length);
    return [first, ...rest.map((line) => dedented(unquoted(line, quotes), columns))].join("\n");
  }
  if (name.startsWith("ATXHeading")) return titleOf(first);
  return [first, ...rest.map((line) => unquoted(line, quotes))].map(bare).join("\n");
}

/** Where the line begins that a shape begins on. */
const begins = new WeakMap<Shape, number>();

function shapeOf(text: string, node: SyntaxNode, quotes: number): Shape {
  const shape: Shape = [node.name];
  begins.set(shape, lineStart(text, node.from));
  if (HOLDS.test(node.name)) {
    const depth = node.name === "Blockquote" ? quotes + 1 : quotes;
    for (const child of inside(node)) {
      if (shape.length > 1 && depth === quotes && isApart(text, child.from)) shape[0] = node.name + LOOSE;
      shape.push(shapeOf(text, child, depth));
    }
  } else shape.push(own(text, node, quotes));
  return shape;
}

export function shape(text: string): Shape {
  const one = parsed(text);
  one.shape ??= [
    "Document",
    ...one.units.map(({ kind, from, to, node }): Shape => {
      if (kind !== "Footnote" && node && !/^(?:Paragraph|LinkReference)$/.test(kind)) return shapeOf(text, node, 0);
      // A footnote is not looked into. Text that one was cut from is less than its node.
      const lines = text.slice(from, to);
      const made: Shape = [kind, kind === "Footnote" ? lines : bareLines(lines)];
      begins.set(made, from);
      return made;
    }),
  ];
  return one.shape;
}

/** The shape with neighbouring lists of one kind as one, tight or loose. */
export function joined([name, ...parts]: Shape): Shape {
  const made: Shape = [name.replace(LOOSE, "")];
  for (const part of parts) {
    const next = typeof part === "string" ? part : joined(part);
    const last = made.at(-1);
    if (typeof next === "string" || !LIST.test(next[0])) made.push(next);
    else if (typeof last === "object" && last[0] === next[0]) last.push(...next.slice(1));
    else if (next.length > 1) made.push(next);
  }
  return made;
}

/** Whether two shapes are the same but for lists that have met. */
export const alike = (one: Shape, other: Shape) => JSON.stringify(joined(one)) === JSON.stringify(joined(other));

/**
 * The shape with others in the place of the block, or with `item` of the list item, whose first line begins at
 * `at`. Null when there is none.
 */
export function replaced(shape: Shape, at: number, item: boolean, by: (own: Shape) => Shape[]): Shape | null {
  for (const [index, part] of shape.entries()) {
    if (typeof part === "string") continue;
    const here = begins.get(part) === at && (!item || part[0].startsWith("ListItem"));
    const below = here || !item ? null : replaced(part, at, item, by);
    if (!here && !below) continue;
    const made: Shape = [...shape];
    made.splice(index, 1, ...(below ? [below] : by(part)));
    begins.set(made, begins.get(shape) ?? -1);
    return made;
  }
  return null;
}

/** Whether a text right above a list goes on in it: over a number other than 1, and over a mark without a text. */
function goesOn(text: string, kind: string, from: number, spared: number): boolean {
  if (!kind.endsWith("List")) return false;
  const first = bare(text.slice(from, lineEnd(text, from)));
  // An empty `-` even underlines it.
  if (/^(?:[-*+]|\d+[.)])$/.test(first)) return lineStart(text, from) !== spared;
  return /^\d/.test(first) && !/^1[.)]/.test(first);
}

/**
 * How many blocks follow another one without a blank line that are blocks of their own to the editor and more
 * of the former one to the daemon and to GitHub. An item without a text whose line begins at `spared` is none.
 */
export function clashes(text: string, spared = -1): number {
  let count = 0;
  const look = (blocks: readonly Pick<Unit, "kind" | "from" | "to" | "node">[]) => {
    for (const [index, { kind, from, node }] of blocks.entries()) {
      const above = blocks[index - 1];
      if (above && !isApart(text, from)) {
        if (kind === "Table" && /List$|^(?:Blockquote|Footnote)$/.test(above.kind)) count++;
        if (goesOn(text, kind, from, spared) && /^(?:Paragraph|Task|LinkReference)$/.test(above.kind)) count++;
      }
      if (node) look(inside(node).map((node) => ({ kind: node.name, from: node.from, to: node.to, node })));
    }
  };
  look(parsed(text).units);
  return count;
}

type Entry = [depth: number, list: "" | "-" | "1", own: string];

function listed(shape: Shape): Entry[] {
  const found: Entry[] = [];
  const walk = ([, ...parts]: Shape, depth: number, list: Entry[1]) => {
    for (const part of parts) {
      if (typeof part === "string") continue;
      const [name, ...blocks] = part;
      if (LIST.test(name)) walk(part, depth, name === "BulletList" ? "-" : "1");
      else if (name === "ListItem") {
        const lists = blocks.filter((block) => LIST.test(block[0] ?? ""));
        found.push([depth, list, JSON.stringify(blocks.filter((block) => !lists.includes(block)))]);
        walk([name, ...lists], depth + 1, "");
      } else found.push([depth, "", JSON.stringify(part)]);
    }
  };
  walk(joined(shape), 0, "");
  return found;
}

/** Each list item and each other block in order: how deep it is, in which kind of list, and its own blocks. */
export const entries = (text: string): Entry[] => listed(shape(text));

/** No node has this name. */
const HERE: Shape = ["here"];

/**
 * The entries of a text with others in the place of those of a block: `by` gets the one that begins on the
 * line at `at` with all that is under it. Null when there is none.
 */
export function entriesWith(text: string, at: number, item: boolean, by: (own: Entry[]) => Entry[]): Entry[] | null {
  let size = 0;
  const marked = replaced(shape(text), at, item, (own) => {
    size = listed(["Document", item ? ["BulletList", own] : own]).length;
    return [item ? ["ListItem", HERE] : HERE, own];
  });
  if (!marked) return null;
  const all = listed(marked);
  const index = all.findIndex(([, , own]) => own.includes(JSON.stringify(HERE)));
  all.splice(index, size + 1, ...by(all.slice(index + 1, index + 1 + size)));
  return all;
}

/** Whether a text has these entries. */
export const reads = (text: string, wanted: Entry[] | null) =>
  !!wanted && JSON.stringify(entries(text)) === JSON.stringify(wanted);

/** The entries of a block by itself. */
export const entriesOf = (block: Shape): Entry[] => listed(["Document", block]);
