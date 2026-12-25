import type { Transaction } from "@codemirror/state";
import { reversible } from "../guard";
import type { Held } from "../held";
import { cellAt, readTable, shown, type TableText, written } from "./read";

/** A position inside the cell, independent of the pipes inserted by the same edit. */
interface Point {
  from: number;
  row: number;
  column: number;
  caret: number;
}
interface Step {
  before: Point | null;
  after: Point | null;
}
const { effect, history } = reversible<Step>(
  ({ before, after }) => ({ before: after, after: before }),
  ({ before, after }, by) => {
    const mapped = (point: Point | null) => point && { ...point, from: by.mapPos(Math.min(by.length, point.from), 1) };
    return { before: mapped(before), after: mapped(after) };
  },
);
export const cellHistory = history;
export const cellStep = (before: Point | null, after: Point | null) => effect.of({ before, after });

export function point(table: TableText, place: Held, column: number): Point {
  const { row, caret } = cellAt(table, place.at - place.from);
  return { from: place.from, row, column, caret };
}

/** Combined typing is undone newest first. The last effect gives the final caret. */
export function destination(tr: Transaction) {
  return tr.effects.filter((e) => e.is(effect)).at(-1)?.value.after;
}
export function restoredCell(tr: Transaction, point: Point): Held | null {
  const { newDoc } = tr;
  // The background parser may not have reached the restored table yet. Read just through
  // this row (and always include the delimiter line), as the grid can draw it independently.
  const { from, number } = newDoc.lineAt(Math.min(newDoc.length, point.from));
  const last = number + point.row + 1;
  if (last > newDoc.lines) return null;
  const table = readTable(newDoc.sliceString(from, newDoc.line(last).to));
  if (typeof table === "string") return null;
  const row = table.rows[point.row];
  if (!row || point.column >= table.columns) return null;
  const cell = row.cells[point.column];
  if (!cell) return { from, at: from + row.to };
  const prefix = shown(table.text.slice(cell.from, cell.to)).slice(0, point.caret);
  return { from, at: from + cell.from + written(prefix).length };
}
