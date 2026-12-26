import type { SyntaxNode } from "../../markdown/language";

export function attached(node: SyntaxNode, start: number): boolean {
  const before = node.prevSibling;
  return !!before && /^(BulletList|OrderedList|Blockquote)$/.test(before.name) && before.to + 1 === start;
}

export function readGrid(node: SyntaxNode, start: number, text: string) {
  return attached(node, start) ? "attached" : readTable(text);
}

/** Positions here are UTF-16 offsets from the beginning of the table. */
export interface Cell {
  from: number;
  to: number;
  open: number;
  close: number;
}
export interface Row {
  from: number;
  to: number;
  cells: readonly Cell[];
  lead: boolean;
  tail: boolean;
}
export interface TableText {
  text: string;
  rows: readonly Row[];
  marks: Row;
  columns: number;
  align: readonly ("" | "left" | "center" | "right")[];
}
export type Untidy = "big" | "long" | "slash";

/** Only horizontal ASCII padding belongs to the Markdown separators. */
export function content(text: string) {
  const start = withoutLeading(text);
  let end = start.length;
  while (end && /[ \t]/.test(start[end - 1]!)) end--;
  return start.slice(0, end);
}
export const withoutLeading = (text: string) => text.replace(/^[ \t]+/, "");

function line(text: string, from: number, to: number): Row | Untidy {
  const cells: Cell[] = [];
  let lead = false,
    tail = false,
    open = from,
    slashes = 0;
  const push = (close: number) => {
    let start = open,
      end = close;
    while (start < end && /[ \t]/.test(text[start]!)) start++;
    while (end > start && /[ \t]/.test(text[end - 1]!)) end--;
    // Leave padding on both sides of an empty cell.
    if (start === close && start > open) start = end = open + 1;
    cells.push({ open, close, from: start, to: end });
  };
  for (let i = from; i < to; i++) {
    if (text[i] === "\\") {
      slashes++;
      continue;
    }
    if (text[i] === "|") {
      if (slashes && !(slashes % 2)) return "slash";
      if (!slashes) {
        if (open === from && !content(text.slice(from, i))) lead = true;
        else push(i);
        if (cells.length > 2000) return "big";
        open = i + 1;
      }
    }
    slashes = 0;
  }
  if (open > from && !content(text.slice(open, to))) tail = true;
  else push(to);
  return { from, to, cells, lead, tail };
}

export function readTable(text: string): TableText | Untidy {
  const rows: Row[] = [];
  let marks: Row | undefined,
    columns = 0;
  for (let from = 0; from < text.length; ) {
    const end = text.indexOf("\n", from);
    const to = end < 0 ? text.length : end;
    const row = line(text, from, to);
    if (typeof row === "string") return row;
    if (!rows.length) columns = row.cells.length;
    else if (!marks) {
      marks = row;
      from = to + 1;
      continue;
    } else if (row.cells.length > columns) return "long";
    if (rows.length > 200 || Math.max(1, rows.length) * columns > 2000) return "big";
    rows.push(row);
    from = to + 1;
  }
  if (!marks || !columns || marks.cells.length !== columns) return "long";
  const align = marks.cells.map(({ from, to }) => {
    const left = text[from] === ":",
      right = text[to - 1] === ":";
    return left ? (right ? "center" : "left") : right ? "right" : "";
  });
  return { text, rows, marks, columns, align };
}

/** Only backslashes just before a bar have two spellings. */
function bars(text: string, write: boolean): string {
  let result = "",
    start = 0;
  for (let i = text.indexOf("|"); i >= 0; i = text.indexOf("|", start)) {
    let before = i;
    while (before > start && text[before - 1] === "\\") before--;
    const n = i - before;
    result += text.slice(start, before) + "\\".repeat(write ? 2 * n + 1 : Math.floor(n / 2)) + "|";
    start = i + 1;
  }
  return result + text.slice(start);
}
export const shown = (source: string) => bars(source, false);
export const written = (text: string) => bars(text, true);

export function cellAt(table: TableText, offset: number): { row: number; column: number | null; caret: number } {
  const { rows, text } = table;
  let row = rows.findIndex((r) => r.to >= offset);
  if (row < 0) row = rows.length - 1;
  const line = rows[row]!;
  const column = line.cells.findIndex((c) => offset >= c.open && offset <= c.close);
  if (column < 0) return { row, column: null, caret: 0 };
  const cell = line.cells[column]!;
  return { row, column, caret: shown(text.slice(cell.from, Math.max(cell.from, Math.min(cell.to, offset)))).length };
}
