import { content, type Row, type TableText, written } from "./read";

export interface Change {
  from: number;
  to?: number;
  insert?: string;
}

/** Keep the unchanged edges in the document, including for history and the mapping of positions. */
function difference(from: number, old: string, next: string): Change {
  let left = 0,
    right = 0;
  while (left < old.length && old[left] === next[left]) left++;
  while (
    right < Math.min(old.length, next.length) - left &&
    old[old.length - 1 - right] === next[next.length - 1 - right]
  )
    right++;
  return { from: from + left, to: from + old.length - right, insert: next.slice(left, next.length - right) };
}

export function cellChange(table: TableText, row: number, column: number, next: string): readonly Change[] | null {
  const line = table.rows[row];
  if (!line || column < 0 || column >= table.columns) return null;
  const { cells, from, to, lead, tail } = line;
  const cell = cells[column],
    text = table.text;
  const value = written(content(next.replace(/\r\n?|\n/g, " ")));
  const old = cell ? text.slice(cell.from, cell.to) : "";
  if (value === old) return null;
  const changes: Change[] = [];
  if (!lead) changes.push({ from, insert: "| " });
  if (cell) {
    const pad = value && cell.to === cell.close && cell.close < to ? " " : "";
    changes.push(difference(cell.from, old, value + pad));
  }
  const last = cells.at(-1);
  const end = tail ? (last?.close ?? from) + 1 : to;
  const close = tail ? "" : last && last.to < to ? "|" : " |";
  const extra = cell ? "" : "  |".repeat(column - cells.length) + " " + value + " |";
  if (close || extra) changes.push({ from: end, insert: close + extra });
  return changes;
}

export type TableEdit = "rowAbove" | "rowBelow" | "columnLeft" | "columnRight" | "removeRow" | "removeColumn";

interface Edited {
  changes: readonly Change[];
  row: number;
  column: number;
}

/** Keep everything between the old separators verbatim, including padding and escaped bars. */
function columnChange(table: TableText, line: Row, at: number, remove: boolean) {
  const { text } = table;
  const { cells, from, to, lead, tail } = line;
  const parts = cells.map(({ open, close }) => text.slice(open, close));
  if (!lead && parts.length && line !== table.marks) parts[0] = " " + parts[0];
  if (!tail && parts.length && line !== table.marks) parts[parts.length - 1] += " ";
  if (remove) {
    if (at < parts.length) parts.splice(at, 1);
    if (!parts.length && cells.length) parts.push("  ");
  } else if (at <= parts.length) {
    parts.splice(at, 0, line === table.marks ? "---" : "  ");
  }
  const first = cells[0],
    last = cells.at(-1);
  const start = lead && first ? first.open - 1 : from;
  const end = tail && last ? last.close + 1 : to;
  const old = text.slice(start, end);
  const next = parts.length ? "|" + parts.join("|") + "|" : old;
  return old === next ? [] : [difference(start, old, next)];
}

export function tableChange(table: TableText, edit: TableEdit, row: number, column: number): Edited | null {
  const { rows, columns, marks } = table;
  const line = rows[row];
  if (!line || column < 0 || column >= columns) return null;
  if (edit === "removeRow") {
    if (!row) return null;
    return { changes: [{ from: line.from - 1, to: line.to }], row: Math.min(row, rows.length - 2), column };
  }
  if (edit === "rowAbove" || edit === "rowBelow") {
    if (!row && edit === "rowAbove") return null;
    const next = edit === "rowAbove" ? row : row + 1;
    const from = next === 1 ? marks.to : rows[next - 1]!.to;
    return { changes: [{ from, insert: "\n|" + "  |".repeat(columns) }], row: next, column: 0 };
  }
  const remove = edit === "removeColumn";
  if (remove && columns === 1) return null;
  const at = edit === "columnRight" ? column + 1 : column;
  const changes = [rows[0]!, marks, ...rows.slice(1)].flatMap((line) => columnChange(table, line, at, remove));
  return { changes, row, column: remove ? Math.min(column, columns - 2) : at };
}
