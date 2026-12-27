import { isolateHistory } from "@codemirror/commands";
import { Decoration, type EditorView } from "@codemirror/view";
import { composing } from "../../../documents/composition";
import type { Drawer } from "../blocks";
import { noteHost, on, SafeWidget, soon } from "../guard";
import { bindFocus, type Held, held, heldElement, hold, remember, unbindFocus } from "../held";
import { entered } from "../touch";
import { cellChange, type TableEdit, tableChange } from "./edit";
import { cellStep, point } from "./history";
import { backTo, caretOf, enterTable, type Grid, grids, indexOf, listenKeys, offsetOf, putCaret, target } from "./keys";
import { menuButton } from "./menu";
import { attached, cellAt, content, readTable, shown, type TableText, withoutLeading, written } from "./read";

const reasons = {
  big: "표가 커서 원문으로 보입니다(200행, 2,000칸까지).",
  long: "머리글보다 칸이 많은 행이 있어 원문으로 보입니다. 넘친 칸은 읽기에서 보이지 않습니다.",
  slash: "역슬래시 두 개 뒤에 | 가 있어 원문으로 보입니다. 읽기에서는 칸이 다르게 나뉠 수 있습니다.",
  attached: "윗글에 붙어 있어 읽기에서는 표로 보이지 않습니다. 사이에 빈 줄을 넣어 주세요.",
};
class Reason extends SafeWidget {
  override readonly block = true;
  constructor(readonly why: keyof typeof reasons) {
    super();
  }
  draw() {
    const dom = document.createElement("div");
    dom.className = "cm-note-reason";
    dom.textContent = reasons[this.why];
    return dom;
  }
  same(other: this) {
    return other.why === this.why;
  }
}

function textOf(table: TableText, row: number, column: number) {
  const cell = table.rows[row]?.cells[column];
  return cell ? shown(table.text.slice(cell.from, cell.to)) : "";
}
function setText(box: HTMLElement, text: string, active: boolean, mapped?: number) {
  const old = box.textContent ?? "";
  if ((active ? content(old) : old) === text) return;
  const caret = active ? (mapped ?? caretOf(box)) : 0;
  box.textContent = text;
  if (active) putCaret(box, Math.min(caret, text.length));
}

function paint(grid: Grid, table: TableText, locked: boolean, all: boolean, offset: number | null = null) {
  const { element, table: before } = grid;
  if (locked && offset === null) grid.current?.removeAttribute("tabindex");
  const every = all || before.columns !== table.columns || before.align.some((a, i) => table.align[i] !== a);
  while (element.rows.length > table.rows.length) element.deleteRow(-1);
  for (const [i, line] of table.rows.entries()) {
    const old = before.rows[i];
    if (!every && old && before.text.slice(old.from, old.to) === table.text.slice(line.from, line.to)) continue;
    const tr =
      element.rows[i] ?? (i === 0 ? element.createTHead() : (element.tBodies[0] ?? element.createTBody())).insertRow();
    const cells = tr.cells;
    while (cells.length > table.columns) tr.deleteCell(-1);
    for (let j = 0; j < table.columns; j++) {
      const text = textOf(table, i, j);
      if (!every && old && text === textOf(before, i, j)) continue;
      let cell = cells[j];
      if (!cell) {
        cell = document.createElement(i ? "td" : "th");
        if (!i) cell.scope = "col";
        const box = document.createElement("div");
        box.setAttribute("role", "textbox");
        box.setAttribute("spellcheck", "false");
        box.setAttribute("aria-label", (i ? i + "행" : "머리글") + " " + (j + 1) + "열");
        cell.append(box);
        tr.append(cell);
      }
      const box = cell.firstElementChild as HTMLElement;
      cell.style.textAlign = table.align[j] || "left";
      if (locked && offset !== null && grid.current === box) box.tabIndex = 0;
      else box.removeAttribute("tabindex");
      const mode = locked ? "false" : "plaintext-only";
      if (box.getAttribute("contenteditable") !== mode) box.setAttribute("contenteditable", mode);
      const active = box === document.activeElement;
      const mapped = active && offset !== null ? cellAt(table, offset).caret : undefined;
      setText(box, text, active, mapped);
    }
  }
  grid.table = table;
  grid.locked = locked;
  if (grid.button && locked) grid.button.remove();
  else if (grid.button && !grid.button.parentNode) grid.dom.append(grid.button);
}

// The caret and history need the new table before dispatch. The drawer can use that
// same parse if the transaction left the table at this position with exactly this text.
const typed = new WeakMap<Held, TableText>();

function input(view: EditorView, grid: Grid, box: HTMLElement, userEvent: string) {
  const { state } = view;
  if (state.readOnly || !view.contentDOM.contains(grid.dom)) return;
  const { row, column } = indexOf(box);
  const from = view.posAtDOM(grid.dom);
  const next = box.textContent ?? "";
  if (state.sliceDoc(from, from + grid.table.text.length) !== grid.table.text) return;
  const change = cellChange(grid.table, row, column, next);
  if (!change) return;
  const changes = state.changes(
    change.map((c) => ({ ...c, from: c.from + from, to: c.to === undefined ? undefined : c.to + from })),
  );
  const doc = changes.apply(state.doc);
  const updated = readTable(doc.sliceString(from, from + grid.table.text.length + changes.newLength - changes.length));
  if (typeof updated === "string") return;
  const cell = updated.rows[row]!.cells[column]!;
  const prefix = withoutLeading(next.slice(0, caretOf(box)));
  const at = from + Math.min(cell.to, cell.from + written(prefix).length);
  const before = state.field(held);
  if (before?.from !== from) return;
  const place = { from, at };
  const step = cellStep(point(grid.table, before, column), point(updated, place, column));
  typed.set(place, updated);
  view.dispatch({
    changes,
    effects: [hold.of(place), step],
    userEvent,
    annotations: userEvent === "input.paste.cell" ? isolateHistory.of("full") : undefined,
  });
}
/** A whole row or column is one isolated history step. */
export function editTable(view: EditorView, edit: TableEdit): boolean {
  const { state } = view;
  const place = state.field(held, false);
  const dom = heldElement(view);
  const grid = dom && grids.get(dom);
  if (!place || !grid?.current || state.readOnly || composing(view)) return false;
  const { from, at } = place;
  const { table } = grid;
  if (state.sliceDoc(from, from + table.text.length) !== table.text) return false;
  const position = cellAt(table, at - from);
  const current = indexOf(grid.current).column;
  const column =
    position.column === null || current >= table.rows[position.row]!.cells.length ? current : position.column;
  const plan = tableChange(table, edit, position.row, column);
  if (!plan) return false;
  const changes = state.changes(
    plan.changes.map((c) => ({ ...c, from: from + c.from, to: c.to === undefined ? undefined : c.to + from })),
  );
  const doc = changes.apply(state.doc);
  const next = readTable(doc.sliceString(from, from + table.text.length + changes.newLength - changes.length));
  const before = point(table, place, column);
  const spec = { changes, userEvent: "input.table", annotations: isolateHistory.of("full") };
  if (typeof next === "string") {
    const line = doc.line(doc.lineAt(from).number + plan.row + (plan.row ? 1 : 0));
    const anchor = Math.min(line.from + 2, line.to);
    state.facet(noteHost)?.say(reasons[next]);
    view.focus();
    view.dispatch({ ...spec, selection: { anchor }, effects: cellStep(before, null), scrollIntoView: true });
  } else {
    const goal = enterTable(from, plan);
    const line = next.rows[plan.row]!;
    const offset = line.cells[plan.column]?.to ?? line.to;
    view.dispatch({
      ...goal,
      ...spec,
      effects: [
        cellStep(before, point(next, { from, at: from + offset }, plan.column)),
        hold.of({ from, at: from + offset }),
        ...[goal.effects ?? []].flat().filter((e) => !e.is(hold)),
      ],
    });
  }
  return true;
}

const ends = new WeakMap<HTMLElement, (() => void)[]>();
function listen(view: EditorView, grid: Grid) {
  const { dom } = grid;
  let first = false;
  bindFocus(
    view,
    dom,
    () => {
      const box = document.activeElement as HTMLElement;
      grid.current = box;
      const from = view.posAtDOM(dom);
      return grid.returning ?? { from, at: from + offsetOf(grid, box) };
    },
    () => backTo(view, grid),
  );
  ends.set(dom, [
    ...listenKeys(view, grid, () => editTable(view, "rowBelow")),
    ...menuButton(view, grid),
    on(view, dom, "compositionstart", () => {
      first = true;
    }),
    on(view, dom, "compositionend", () => {
      first = false;
    }),
    on(view, dom, "input", (event) => {
      const kind = composing(view) ? (first ? "input.type.compose.start" : "input.type.compose") : "input.type";
      first = false;
      input(view, grid, event.target as HTMLElement, kind);
    }),
    on<ClipboardEvent>(view, dom, "paste", (event) => {
      event.preventDefault();
      const text = event.clipboardData?.getData("text/plain").replace(/\r\n?|\n|\t/g, " ");
      if (!text || view.state.readOnly || composing(view)) return;
      const box = event.target as HTMLElement;
      const selected = document.getSelection();
      if (!selected?.rangeCount) return;
      const range = selected.getRangeAt(0);
      if (!box.contains(range.commonAncestorContainer)) return;
      range.deleteContents();
      const node = document.createTextNode(text);
      range.insertNode(node);
      selected.collapse(node, text.length);
      input(view, grid, box, "input.paste.cell");
    }),
    on(view, dom, "focusout", (event) => {
      const box = event.target as HTMLElement;
      if (!dom.contains(box) || !box.parentElement || composing(view)) return;
      const { row, column } = indexOf(box);
      setText(box, textOf(grid.table, row, column), false);
    }),
    on<MouseEvent>(view, dom, "mousedown", (event) => {
      if (event.button !== 0 || view.state.readOnly || composing(view)) return;
      const clicked = event.target as HTMLElement;
      if (clicked.closest('button,[role="textbox"]')) return;
      const tr = Array.from(grid.element.rows).find((row) => row.getBoundingClientRect().bottom >= event.clientY);
      if (!tr) return;
      const td = clicked.closest("td,th") as HTMLTableCellElement | null;
      const box = target(grid, tr.rowIndex, td?.cellIndex ?? Infinity);
      event.preventDefault();
      box.focus();
      putCaret(box, box.textContent!.length);
    }),
  ]);
}

class Cells extends SafeWidget {
  override readonly block = true;
  constructor(
    readonly table: TableText,
    readonly locked: boolean,
    readonly offset: number | null,
  ) {
    super();
  }
  override get estimatedHeight() {
    return this.table.rows.length * 31 + 10;
  }
  same(other: this) {
    return this.table.text === other.table.text && this.locked === other.locked && this.offset === other.offset;
  }
  draw(view: EditorView) {
    const previous = this.offset !== null && heldElement(view);
    if (previous && grids.has(previous)) {
      this.redraw(previous, view);
      return previous;
    }
    const dom = document.createElement("div"),
      scroll = document.createElement("div"),
      element = document.createElement("table");
    dom.className = "cm-note-grid";
    scroll.append(element);
    dom.append(scroll);
    const grid = { view, dom, element, table: this.table, locked: this.locked };
    grids.set(dom, grid);
    paint(grid, this.table, this.locked, true, this.offset);
    listen(view, grid);
    if (this.offset !== null) remember(view, dom);
    return dom;
  }
  override redraw(dom: HTMLElement, view: EditorView) {
    const grid = grids.get(dom);
    if (!grid) return false;
    const changed = grid.locked;
    const active = dom.contains(document.activeElement);
    paint(grid, this.table, this.locked, changed !== this.locked, this.offset);
    if (this.offset !== null) {
      remember(view, dom);
      const { row, column } = cellAt(this.table, this.offset);
      const current = grid.current;
      if (
        current &&
        active &&
        (!current.isConnected ||
          indexOf(current).row !== row ||
          (column !== null && indexOf(current).column !== column) ||
          changed !== this.locked)
      )
        soon(view, () => backTo(view, grid));
    }
    return true;
  }
  override gone(dom: HTMLElement) {
    const view = grids.get(dom)?.view;
    if (!view) return;
    soon(view, () => {
      if (dom.isConnected) return;
      unbindFocus(dom);
      for (const off of ends.get(dom) ?? []) off();
      ends.delete(dom);
    });
  }
}

export const table: Drawer = {
  draw(state, seen) {
    if (seen.name !== "Table") return null;
    const { node, from, to, text } = seen;
    const focus = state.field(held, false);
    const cached = focus?.from === from ? typed.get(focus) : undefined;
    const parsed = attached(node, seen.shift) ? "attached" : cached?.text === text ? cached : readTable(text);
    if (typeof parsed === "string")
      return [Decoration.widget({ block: true, side: -1, widget: new Reason(parsed) }).range(from)];
    if (entered(state, from, to)) return null;
    const widget = new Cells(parsed, state.readOnly, focus?.from === from ? focus.at - from : null);
    return [Decoration.replace({ block: true, widget }).range(from, to)];
  },
};
