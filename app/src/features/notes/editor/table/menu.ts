import type { EditorView } from "@codemirror/view";
import type { MenuItem } from "../../../../ui";
import { composing, heldSinceComposing } from "../../../documents/composition";
import { blockItems, refused } from "../../blocks/run";
import { unitAt } from "../../blocks/unit";
import { later, noteHost, on } from "../guard";
import { held, heldElement } from "../held";
import type { TableEdit } from "./edit";
import { editTable } from "./grid";
import { type Grid, grids, indexOf, target } from "./keys";

export function tableItems(view: EditorView): MenuItem[] {
  const { state } = view;
  const place = state.field(held, false),
    dom = heldElement(view);
  const grid = dom && grids.get(dom);
  if (state.readOnly || !place || !grid?.current) return [];
  const unit = unitAt(state, place.from);
  if (!unit || unit === "unread" || unit.kind !== "Table") return [];
  const { row } = indexOf(grid.current);
  const { text, columns } = grid.table;
  const id = state.facet(noteHost)?.docId();
  const item = (label: string, edit: TableEdit): MenuItem => ({
    label,
    afterClose: true,
    danger: edit.startsWith("remove"),
    onSelect() {
      const { state } = view;
      if (state.readOnly) return;
      const at = state.field(held, false);
      if (
        state.facet(noteHost)?.docId() !== id ||
        at?.from !== place.from ||
        grid.table.text !== text ||
        heldElement(view) !== dom
      )
        return void refused(view, "changed");
      if (composing(view)) return void refused(view, "composing");
      editTable(view, edit);
    },
  });
  return [
    ...(row ? [item("위에 행 추가", "rowAbove")] : []),
    item("아래에 행 추가", "rowBelow"),
    item("왼쪽에 열 추가", "columnLeft"),
    item("오른쪽에 열 추가", "columnRight"),
    ...(row ? [item("행 삭제", "removeRow")] : []),
    ...(columns > 1 ? [item("열 삭제", "removeColumn")] : []),
    { label: "표", items: blockItems(view, unit), onSelect() {} },
  ];
}
function open(view: EditorView, grid: Grid, anchor: HTMLElement) {
  if (view.state.readOnly || composing(view) || heldSinceComposing(view)) return;
  if (heldElement(view) !== grid.dom) target(grid, Infinity, Infinity).focus({ preventScroll: true });
  const items = tableItems(view);
  const { left: x, bottom: y } = anchor.getBoundingClientRect();
  if (items.length) view.state.facet(noteHost)?.menu({ x, y }, items, "표 메뉴");
}

export function menuButton(view: EditorView, grid: Grid) {
  const button = document.createElement("button");
  button.type = "button";
  button.tabIndex = -1;
  button.className = "cm-note-table-menu";
  button.setAttribute("aria-label", "표 메뉴");
  button.textContent = "⋯";
  grid.button = button;
  if (!grid.locked) grid.dom.append(button);
  return [
    on(view, button, "mousedown", (event) => event.preventDefault()),
    on(view, button, "click", () => open(view, grid, button)),
    on<KeyboardEvent>(view, grid.dom, "keydown", (event) => {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      if (view.state.readOnly || event.isComposing || event.keyCode === 229 || composing(view)) return;
      event.preventDefault();
      const off = on<MouseEvent>(view, document, "contextmenu", (event) => {
        if (event.button !== 2) event.preventDefault();
      });
      const up = on(view, document, "keyup", () => {
        up();
        later(view, off);
      });
      open(view, grid, event.target as HTMLElement);
    }),
  ];
}
