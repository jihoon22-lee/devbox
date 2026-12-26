import { redo, undo } from "@codemirror/commands";
import {
  type EditorState,
  type Extension,
  Prec,
  StateEffect,
  Transaction,
  type TransactionSpec,
} from "@codemirror/state";
import { type EditorView, runScopeHandlers } from "@codemirror/view";
import { interrupted } from "../../../../workbench/open";
import { composing, heldSinceComposing } from "../../../documents/composition";
import { unitAt } from "../../blocks/unit";
import type { SeenPlace } from "../../viewPlace";
import { atEdge, drawnAt } from "../blocks";
import { filter, handlers, keys, listener, on, plugin, soon } from "../guard";
import { type Held, held, heldElement, hold, holding, inSource } from "../held";
import { destination } from "./history";
import { cellAt, content, readGrid, type TableText, withoutLeading, written } from "./read";

interface Goal {
  row: number;
  column: number;
  at?: "start" | "end";
  caret?: number;
}
const goalAt = StateEffect.define<Goal>();
export function enterTable(from: number, goal: Goal): TransactionSpec {
  return { selection: { anchor: from }, effects: [hold.of({ from, at: from }), goalAt.of(goal)], userEvent: "select" };
}

export interface Grid {
  view: EditorView;
  dom: HTMLElement;
  locked: boolean;
  element: HTMLTableElement;
  table: TableText;
  /** The source has no distinct offsets for several missing cells at the end of a short row. */
  current?: HTMLElement;
  returning?: Held;
  button?: HTMLButtonElement;
}
export const grids = new WeakMap<HTMLElement, Grid>();
export function indexOf(box: HTMLElement) {
  const td = box.parentElement as HTMLTableCellElement;
  return { row: (td.parentElement as HTMLTableRowElement).rowIndex, column: td.cellIndex };
}
export function offsetOf(grid: Grid, box: HTMLElement, caret?: number) {
  const { row, column } = indexOf(box);
  const line = grid.table.rows[row]!;
  const cell = line.cells[column];
  if (!cell) return line.to;
  if (caret === undefined) return cell.to;
  const prefix = withoutLeading((box.textContent ?? "").slice(0, caret));
  return Math.min(cell.to, cell.from + written(prefix).length);
}
export function caretOf(box: HTMLElement) {
  const sel = document.getSelection();
  if (!sel?.focusNode || !box.contains(sel.focusNode)) return box.textContent?.length ?? 0;
  const range = document.createRange();
  range.selectNodeContents(box);
  range.setEnd(sel.focusNode, sel.focusOffset);
  return range.toString().length;
}
export function putCaret(box: HTMLElement, at: number) {
  const walker = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
  let node = walker.nextNode();
  while (node) {
    const n = node.textContent?.length ?? 0;
    if (at <= n) return document.getSelection()?.collapse(node, at);
    at -= n;
    node = walker.nextNode();
  }
  document.getSelection()?.collapse(box, box.childNodes.length);
}
export function target(grid: Grid, row: number, column: number) {
  return grid.element.rows[Math.min(row, grid.table.rows.length - 1)]!.cells[Math.min(column, grid.table.columns - 1)]!
    .firstElementChild as HTMLElement;
}
function focus(box: HTMLElement, caret: number) {
  box.focus({ preventScroll: true });
  if (box.contentEditable !== "false") putCaret(box, caret);
  box.scrollIntoView?.({ block: "nearest", inline: "nearest" });
}
export function backTo(view: EditorView, grid: Grid, goal?: Goal) {
  const place = view.state.field(held, false);
  if (!place || heldElement(view) !== grid.dom || composing(view)) return;
  const { row, column, caret } = cellAt(grid.table, place.at - place.from);
  const current = grid.current;
  const same = current?.isConnected && offsetOf(grid, current) === place.at - place.from;
  const index =
    goal?.column ??
    (same || column === null
      ? current?.parentElement
        ? (current.parentElement as HTMLTableCellElement).cellIndex
        : 0
      : column);
  const box = target(grid, goal?.row ?? row, index < 0 ? Infinity : index);
  if (!goal || goal.caret !== undefined) grid.returning = place;
  try {
    focus(box, goal?.caret ?? (goal ? (goal.at === "start" ? 0 : box.textContent!.length) : caret));
  } finally {
    grid.returning = undefined;
  }
}

/** Observe the native caret while it still belongs to a cell. No editor selection or input. */
function rememberCaret(view: EditorView) {
  const dom = heldElement(view),
    place = view.state.field(held, false);
  const grid = dom && grids.get(dom);
  const box = grid?.current;
  if (
    !grid ||
    !place ||
    grid.returning ||
    !box ||
    document.activeElement !== box ||
    !box.contains(document.getSelection()?.focusNode ?? null) ||
    composing(view) ||
    view.state.readOnly
  )
    return;
  const at = place.from + offsetOf(grid, box, caretOf(box));
  if (at !== place.at) view.dispatch({ effects: hold.of({ from: place.from, at }) });
}

export function cellPlace(view: EditorView): SeenPlace | null {
  const dom = heldElement(view);
  const grid = dom && grids.get(dom);
  const box = grid?.current;
  if (!grid || !box?.isConnected) return null;
  const at = box === document.activeElement ? offsetOf(grid, box, caretOf(box)) : undefined;
  const place = view.state.field(held);
  if (!place) return null;
  return {
    pos: at === undefined ? place.at : place.from + at,
    y: box.getBoundingClientRect().top - view.scrollDOM.getBoundingClientRect().top,
  };
}

export function enterTableAt(view: EditorView, pos: number, found = false): boolean {
  const { state } = view;
  // A saved scroll position can point into a grid even when the cursor is elsewhere.
  const { main, ranges } = state.selection;
  if (ranges.length !== 1 || main.anchor !== pos || (!found && !main.empty)) return false;
  if (state.readOnly || state.field(held, false) === undefined || inSource(state) || composing(view)) return false;
  const unit = unitAt(state, pos);
  if (!unit || unit === "unread" || unit.kind !== "Table" || !unit.node || pos < unit.from || pos > unit.to)
    return false;
  const table = readGrid(unit.node, unit.from, state.sliceDoc(unit.from, unit.to));
  if (typeof table === "string" || cellAt(table, pos - unit.from).column === null) return false;
  view.dispatch({
    selection: { anchor: unit.from },
    effects: hold.of({ from: unit.from, at: pos }),
    userEvent: found ? "select.search" : undefined,
    annotations: found ? Transaction.addToHistory.of(false) : undefined,
  });
  return true;
}

function leave(view: EditorView, grid: Grid, forward: boolean, key: string) {
  const from = view.posAtDOM(grid.dom),
    to = from + grid.table.text.length;
  const end = to === view.state.doc.length;
  let anchor = forward ? to + 1 : from - 1;
  const append = forward && end && key === "Enter" && !view.state.readOnly;
  if (end && key === "Escape") anchor = from ? from - 1 : 0;
  if (anchor < 0 || (!append && anchor > view.state.doc.length)) return;
  view.focus();
  view.dispatch({
    changes: append ? { from: to, insert: "\n" } : undefined,
    selection: { anchor },
    scrollIntoView: true,
    userEvent: append ? "input" : "select",
  });
}

function vertical(view: EditorView, grid: Grid, box: HTMLElement, delta: number) {
  const sel = document.getSelection();
  const caret = sel?.rangeCount ? sel.getRangeAt(0).getBoundingClientRect() : null;
  const edge = document.createRange();
  edge.selectNodeContents(box);
  const lines = Array.from(edge.getClientRects());
  const line = delta > 0 ? lines.at(-1) : lines[0];
  // Ctrl+Home and Ctrl+End can collapse on the editable element, without a text rectangle.
  const at = caretOf(box);
  const rect = at === 0 ? lines[0] : at === box.textContent?.length ? lines.at(-1) : caret;
  if (rect?.height && line && (delta > 0 ? rect.bottom < line.top : rect.top > line.bottom)) return false;
  const { row, column } = indexOf(box);
  if (row + delta < 0 || row + delta >= grid.table.rows.length) leave(view, grid, delta > 0, "Arrow");
  else {
    const next = target(grid, row + delta, column);
    edge.selectNodeContents(next);
    const line = delta > 0 ? edge.getClientRects()[0] : Array.from(edge.getClientRects()).at(-1);
    const range =
      line &&
      rect &&
      document.caretRangeFromPoint?.(
        at && at === box.textContent?.length ? rect.right : rect.left,
        (line.top + line.bottom) / 2,
      );
    const point = range && next.contains(range.startContainer) ? range : null;
    focus(next, Math.min(at, next.textContent!.length));
    if (point) sel?.collapse(point.startContainer, point.startOffset);
  }
  return true;
}
function pressed(view: EditorView, grid: Grid, event: KeyboardEvent, add: () => void) {
  const box = event.target as HTMLElement;
  const { key, ctrlKey, metaKey, altKey, shiftKey } = event;
  if (composing(view) || event.isComposing || event.keyCode === 229) return;
  const mod = ctrlKey || metaKey;
  const sel = document.getSelection();
  // Chromium can put the selection in the enclosing editor at these two boundaries.
  if (mod && !shiftKey && !altKey && (key === "Home" || key === "End")) {
    event.preventDefault();
    putCaret(box, key === "Home" ? 0 : box.textContent!.length);
    return;
  }
  if (mod && key.toLowerCase() === "a") {
    event.preventDefault();
    if (box.textContent && sel?.toString() !== box.textContent) sel?.selectAllChildren(box);
    else {
      view.focus();
      view.dispatch({ selection: { anchor: 0, head: view.state.doc.length }, userEvent: "select" });
    }
    return;
  }
  if (mod || altKey || key === "F3" || key === "ContextMenu" || key === "F10") {
    if ((mod && /^(z|y|s|f|g|k)$/i.test(key)) || (altKey && /^Arrow(Up|Down)$/.test(key)) || key === "F3") {
      event.preventDefault();
      runScopeHandlers(view, event, "editor");
    }
    return;
  }
  if (shiftKey && key !== "Tab") return;
  const { row, column } = indexOf(box);
  const { rows, columns } = grid.table;
  if (key === "ArrowDown" || key === "ArrowUp") {
    if (vertical(view, grid, box, key === "ArrowDown" ? 1 : -1)) event.preventDefault();
    return;
  }
  if (key === "Escape" || key === "Enter") {
    event.preventDefault();
    if (key === "Escape" || row + 1 === rows.length) leave(view, grid, true, key);
    else focus(target(grid, row + 1, column), 0);
    return;
  }
  if (key !== "Tab" && key !== "ArrowLeft" && key !== "ArrowRight") return;
  const forward = key === "ArrowRight" || (key === "Tab" && !shiftKey);
  if (key !== "Tab" && (!sel?.isCollapsed || caretOf(box) !== (forward ? box.textContent!.length : 0))) return;
  event.preventDefault();
  if (key === "Tab" && heldSinceComposing(view)) return;
  const index = row * columns + column + (forward ? 1 : -1);
  if (key === "Tab" && index === rows.length * columns) return add();
  if (index < 0 || index >= rows.length * columns) return leave(view, grid, forward, key);
  const next = target(grid, Math.floor(index / columns), index % columns);
  focus(next, forward ? 0 : next.textContent!.length);
}

export function listenKeys(view: EditorView, grid: Grid, add: () => void) {
  return [
    on(view, grid.dom, "keyup", () => rememberCaret(view)),
    on(view, grid.dom, "pointerup", () => rememberCaret(view)),
    on<KeyboardEvent>(view, grid.dom, "keydown", (event) => pressed(view, grid, event, add)),
    on<InputEvent>(view, grid.dom, "beforeinput", (event) => {
      if (event.inputType === "historyUndo" || event.inputType === "historyRedo") {
        event.preventDefault();
        if (!composing(view)) (event.inputType === "historyUndo" ? undo : redo)(view);
      } else if (event.inputType === "insertParagraph" || event.inputType === "insertLineBreak") event.preventDefault();
    }),
  ];
}

function tableAt(state: EditorState, pos: number) {
  const block = pos >= 0 && pos <= state.doc.length && drawnAt(state, pos);
  if (!block) return null;
  const unit = unitAt(state, block.from);
  return unit && unit !== "unread" && unit.kind === "Table" ? block : null;
}

const step = (forward: boolean, vertical: boolean) => (view: EditorView) => {
  const { state } = view;
  const { head, empty } = state.selection.main;
  if (!empty || state.selection.ranges.length !== 1 || composing(view)) return false;
  const line = state.doc.lineAt(head),
    edge = forward ? line.to : line.from;
  if (vertical ? !atEdge(view, head, edge, forward) : edge !== head) return false;
  const block = tableAt(state, edge + (forward ? 1 : -1));
  if (!block) return false;
  if (state.readOnly) {
    const anchor = forward ? block.to + 1 : block.from - 1;
    if (anchor >= 0 && anchor <= state.doc.length) view.dispatch({ selection: { anchor }, scrollIntoView: true });
  } else
    view.dispatch(
      enterTable(block.from, {
        row: forward ? 0 : Infinity,
        column: forward || vertical ? 0 : Infinity,
        at: forward ? "start" : "end",
      }),
    );
  return true;
};

const protect = filter((tr) => {
  const state = tr.startState;
  if (!tr.isUserEvent("delete") || tr.isUserEvent("delete.block") || !state.selection.ranges.every((r) => r.empty))
    return tr;
  let go: TransactionSpec | undefined;
  tr.changes.iterChangedRanges((from, to) => {
    const line = state.doc.lineAt(from);
    const above = line.from > 0 && !content(line.text) ? tableAt(state, line.from - 1) : null;
    const block =
      tableAt(state, from) ?? tableAt(state, to) ?? (to > line.to && content(state.doc.lineAt(to).text) ? above : null);
    if (!block) return;
    const near = state.selection.main.head <= block.from ? 0 : Infinity;
    go = enterTable(block.from, { row: near, column: near, at: near ? "end" : "start" });
  });
  return go ?? tr;
});

export const tableKeys: Extension = [
  holding,
  plugin((view) => {
    const off = on(view, document, "selectionchange", () => rememberCaret(view));
    return { destroy: off };
  }),
  protect,
  // The stock history map supplies Shift+Ctrl+Z only on Linux.
  keys([{ key: "Ctrl-Shift-z", run: (view) => !!heldElement(view) && redo(view) }]),
  Prec.high(
    keys(
      ["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp"].map((key, i) => ({ key, run: step(i % 2 === 0, i >= 2) })),
    ),
  ),
  handlers({
    mousedown(event, view) {
      const { state } = view;
      if (event.button !== 0 || event.shiftKey || state.readOnly || composing(view)) return false;
      const end = tableAt(state, state.doc.length);
      if (!end || event.clientY < view.documentTop + view.lineBlockAt(end.to).bottom) return false;
      view.dispatch(enterTable(end.from, { row: Infinity, column: 0 }));
      return true;
    },
  }),
  listener(({ view, state, startState, transactions, docChanged }) => {
    const place = state.field(held, false),
      before = startState.field(held, false);
    const history = transactions.some((tr) => tr.isUserEvent("undo") || tr.isUserEvent("redo"));
    const goal =
      transactions.flatMap((tr) => tr.effects).find((e) => e.is(goalAt))?.value ??
      (history ? (destination(transactions.at(-1)!) ?? undefined) : undefined);
    if (!place && !before) return;
    if (!history && !goal && !docChanged && place === before) return;
    soon(view, () => {
      if (view.state.field(held, false) !== place || composing(view)) return;
      if (!place) {
        if (before && (history || transactions.some((tr) => tr.isUserEvent("delete.block")))) view.focus();
        return;
      }
      const dom = heldElement(view);
      const grid = dom && grids.get(dom);
      // The selection came first. Keep it if the cell cannot take focus after the redraw.
      if (transactions.some((tr) => tr.isUserEvent("select.search")) && (!grid || !view.hasFocus || interrupted())) {
        view.dispatch({ selection: startState.selection, annotations: Transaction.addToHistory.of(false) });
        return;
      }
      if (!drawnAt(view.state, place.from) || (!grid && before && tableAt(startState, before.from))) {
        view.focus();
        view.dispatch({ selection: { anchor: place.at }, userEvent: "select" });
      } else if (
        docChanged &&
        (view.state.selection.main.head !== place.from ||
          !view.state.selection.main.empty ||
          view.state.selection.ranges.length !== 1)
      ) {
        // History supplies its own selection. Other non-store changes may map the cursor to the left.
        view.dispatch({
          selection: { anchor: place.from },
          effects: goal ? [hold.of(place), goalAt.of(goal)] : hold.of(place),
          userEvent: "select",
        });
      } else if (
        grid &&
        (history ||
          goal ||
          !before ||
          (!grid.dom.contains(document.activeElement) &&
            transactions.some((tr) => tr.isUserEvent("move") || tr.isUserEvent("input.block"))))
      ) {
        if (goal || history || !grid.dom.contains(document.activeElement)) backTo(view, grid, goal);
      }
    });
  }),
];
