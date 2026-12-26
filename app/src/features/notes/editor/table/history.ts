import { syntaxTree } from "@codemirror/language";
import { type ChangeDesc, ChangeSet, MapMode, type Transaction } from "@codemirror/state";
import { reversible } from "../guard";
import type { Held } from "../held";
import { cellAt, readTable, shown, type TableText, written } from "./read";

/** Offsets relative to the table travel with it when a block command changes its start. */
interface Point {
  from: number;
  end: number;
  line: number;
  last: number;
  at: number | null;
  header: number;
  column: number;
  caret: number;
  rowText: string;
  value?: string;
  inserted?: readonly { from: number; to: number }[];
}
interface Step {
  before: Point | null;
  after: Point | null;
  change?: ChangeDesc;
}

function mapped(p: Point | null, by: ChangeDesc): Point | null {
  if (!p) return null;
  const from = by.mapPos(Math.min(by.length, p.from), 1);
  const pos = (at: number) => Math.min(by.length, p.from + at);
  const offset = (at: number, side = 1) => by.mapPos(pos(at), side) - from;
  const at = p.at === null ? null : by.mapPos(pos(p.at), 1, MapMode.TrackDel);
  const line = offset(p.line);
  const last = offset(p.last, -1);
  // A moved range was removed and inserted elsewhere. Identical text that was
  // already in the table must not take the place of a deleted row or cell.
  let inserted = p.inserted?.map((r) => ({ from: offset(r.from), to: offset(r.to, -1) }));
  if (!inserted && (at === null || last <= line)) {
    inserted = [];
    by.iterChangedRanges((_a, _b, start, end) => {
      if (end > start) inserted!.push({ from: start - from, to: end - from });
    });
  }
  return {
    ...p,
    inserted,
    from,
    end: offset(p.end, -1),
    line,
    last,
    at: at === null ? null : at - from,
    header: offset(p.header),
  };
}
const { effect, history } = reversible<Step>(
  ({ before, after }, tr) => ({ before: after, after: before, change: tr.changes.invertedDesc }),
  ({ before, after, change }, by) => {
    // When joining typing, CodeMirror supplies the older undo ChangeSet. The latest
    // caret (needed by redo) already belongs to the combined input document.
    if (change && by instanceof ChangeSet && change.newLength === by.length) {
      return { before, after: mapped(after, by), change: change.composeDesc(by) };
    }
    // History maps the pending command in its input document. Its destination is in
    // the output document, on the other side of the same change as the saved selection.
    if (!change || by.length !== change.length) return { before: mapped(before, by), after: mapped(after, by) };
    return {
      before: mapped(before, by),
      after: mapped(after, by.mapDesc(change, true)),
      change: change.mapDesc(by),
    };
  },
);
export const cellHistory = history;
export const cellStep = (before: Point | null, after: Point | null) => effect.of({ before, after });

export function point(table: TableText, place: Held, column: number): Point {
  const at = place.at - place.from;
  const { row, caret } = cellAt(table, at);
  const line = table.rows[row]!;
  const cell = line.cells[column];
  return {
    from: place.from,
    end: table.text.length,
    line: line.from,
    last: line.to,
    at,
    header: table.rows[0]!.cells[column]!.from,
    column,
    caret: cell ? caret : 0,
    rowText: table.text.slice(line.from, line.to),
    value: cell && table.text.slice(cell.from, cell.to),
  };
}

/** Combined typing is undone newest first. The last effect gives the final caret. */
export function destination(tr: Transaction) {
  const p = tr.effects.filter((e) => e.is(effect)).at(-1)?.value.after;
  if (!p) return p;
  const doc = tr.newDoc;
  const from = doc.lineAt(Math.min(doc.length, p.from)).from;
  // When parsing is late the grid still draws from its own lines.
  const node = syntaxTree(tr.state).topNode.childAfter(from);
  const end =
    node?.name === "Table" && doc.lineAt(node.from).from === from
      ? node.to
      : Math.max(from, Math.min(doc.length, p.from + p.end));
  const table = readTable(doc.sliceString(from, end));
  if (typeof table === "string") return null;
  const { rows, text } = table;
  const inserted = (at: number) => p.inserted?.some((r) => r.from <= at && at < r.to);
  const moved = p.last <= p.line;
  let row = moved
    ? rows.findIndex((r) => inserted(r.from) && text.slice(r.from, r.to) === p.rowText)
    : rows.findIndex((r) => r.from <= p.line && p.line <= r.to);
  const lost = row < 0;
  if (lost) row = 0;
  const line = rows[row]!;
  const here = p.at === null ? null : cellAt(table, p.at);
  let column = p.column;
  if (lost) column = 0;
  else if (p.value === undefined) column = cellAt(table, p.header).column ?? p.column;
  else if (!moved) {
    column =
      here?.row === row && here.column !== null
        ? here.column
        : line.cells.findIndex((c) => inserted(c.from) && text.slice(c.from, c.to) === p.value);
  }
  if (column < 0) column = Math.min(p.column, Math.max(0, line.cells.length - 1));
  column = Math.min(column, table.columns - 1);
  const cell = line.cells[column];
  if (!cell) return { place: { from, at: from + line.to }, row, column, caret: 0 };
  const caret = !moved && !lost && here?.row === row && here.column === column ? here.caret : p.caret;
  const prefix = shown(text.slice(cell.from, cell.to)).slice(0, caret);
  return { place: { from, at: from + cell.from + written(prefix).length }, row, column, caret: prefix.length };
}
