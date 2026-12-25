import { type TableText, written } from "./read";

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
  const value = written(next.trim());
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
