import type { PointerEvent as ReactPointerEvent } from "react";
import { create } from "zustand";
import { type Edge, findPane, type Layout } from "./layout";
import { type Moved, moved, moveTo, type Place } from "./menus";
import { useWorkbench } from "./store";

export type Dragged = Moved;
export type Drop = Place;
/** The drag under way. Both are absent when there is none; `drop` also where nothing would change. */
export const useDrag = create<{ dragged?: Dragged; drop?: Drop }>(() => ({}));

/** A press that moves no further than this is a click. */
const SLACK = 5;
let cancel: (() => void) | undefined;
export const cancelDrag = () => cancel?.();

const inside = (rect: DOMRect, x: number, y: number) =>
  x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;

const there = (layout: Layout, what: Dragged) =>
  "tab" in what ? layout.tabs.some((tab) => tab.id === what.tab) : !!findPane(layout, what.pane);

/** The place in the row that a tab dropped at `x` gets, counted as the row will be after the move. */
function indexAt(area: Element, layout: Layout, what: Dragged, x: number): number {
  const tabs = [...area.querySelectorAll("[data-tab-id]")];
  // Tabs past the end of the list are hidden under the buttons: right of the list is the end of the row.
  const seen = area.querySelector('[role="tablist"]')!.getBoundingClientRect();
  const gap =
    x >= seen.right
      ? tabs.length
      : tabs.filter((button) => {
          const rect = button.parentElement!.getBoundingClientRect();
          return rect.left + rect.width / 2 < x;
        }).length;
  const from = "tab" in what ? layout.tabs.findIndex((tab) => tab.id === what.tab) : -1;
  const index = from >= 0 && gap > from ? gap - 1 : gap;
  // Pinned and other tabs keep to their own group.
  const pinned = layout.tabs.filter((tab) => tab.pinned).length;
  const fixed = "tab" in what && layout.tabs[from]?.pinned;
  return fixed ? Math.min(index, pinned - 1) : Math.max(index, pinned);
}

export function edgeAt(rect: DOMRect, x: number, y: number): Edge {
  const across = (x - rect.left) / rect.width;
  const down = (y - rect.top) / rect.height;
  const near: [Edge, number][] = [
    ["left", across],
    ["right", 1 - across],
    ["up", down],
    ["down", 1 - down],
  ];
  return near.reduce((best, next) => (next[1] < best[1] ? next : best))[0];
}

/** Where a release at the point would put `what`, or nothing when the layout would stay. */
function dropAt(area: Element, what: Dragged, x: number, y: number): Drop | undefined {
  const { layout } = useWorkbench.getState();
  const row = area.querySelector("[data-drop-tabs]");
  let place: Drop | undefined;
  if (row && inside(row.getBoundingClientRect(), x, y)) place = { index: indexAt(area, layout, what, x) };
  else
    for (const pane of area.querySelectorAll("[data-pane-target]")) {
      const rect = pane.getBoundingClientRect();
      if (inside(rect, x, y)) place = { beside: pane.getAttribute("data-pane-target")!, edge: edgeAt(rect, x, y) };
    }
  return place && moved(layout, what, place) !== layout ? place : undefined;
}

/** The release that ends a drag still sends a click, which must not open the tab. */
function swallowClick(pointerId: number) {
  const off = () => {
    window.removeEventListener("click", swallow, true);
    window.removeEventListener("pointerdown", off, true);
    window.removeEventListener("pointerup", released, true);
    window.removeEventListener("pointercancel", released, true);
  };
  const swallow = (event: MouseEvent) => {
    // A click without a pointer press came from the keyboard.
    if (event.detail === 0) return;
    event.preventDefault();
    event.stopPropagation();
    off();
  };
  const released = (event: PointerEvent) => {
    if (event.pointerId === pointerId) setTimeout(off);
  };
  window.addEventListener("click", swallow, true);
  window.addEventListener("pointerdown", off, true);
  window.addEventListener("pointerup", released, true);
  window.addEventListener("pointercancel", released, true);
}

/** Windows sends the menu key's `contextmenu` at its release: that would open the webview's own menu. */
function swallowRelease(key: string) {
  const off = () => {
    window.removeEventListener("keyup", released, true);
    window.removeEventListener("blur", off);
  };
  const released = (event: KeyboardEvent) => {
    if (event.key !== key) return;
    event.preventDefault();
    off();
  };
  window.addEventListener("keyup", released, true);
  window.addEventListener("blur", off);
}

/** Follows a press on a tab or a pane head. Pointer events: a shell or a frame would take an HTML drag first. */
export function beginDrag(event: ReactPointerEvent<HTMLElement>, dragged: Dragged): void {
  if (event.button !== 0) return;
  cancel?.();
  const source = event.currentTarget;
  const area = source.closest("[data-workbench]");
  if (!area) return;
  const { pointerId, clientX, clientY } = event;
  let dragging = false;
  source.setPointerCapture?.(pointerId);

  const move = (next: PointerEvent) => {
    if (next.pointerId !== pointerId) return;
    if (!dragging) {
      if (Math.hypot(next.clientX - clientX, next.clientY - clientY) <= SLACK) return;
      dragging = true;
      swallowClick(pointerId);
    }
    useDrag.setState({ dragged, drop: dropAt(area, dragged, next.clientX, next.clientY) }, true);
  };
  const up = (next: PointerEvent) => {
    if (next.pointerId !== pointerId) return;
    const drop = dragging ? dropAt(area, dragged, next.clientX, next.clientY) : undefined;
    stop();
    if (drop) moveTo(dragged, drop);
  };
  const lost = (next: Event) => {
    if ((next as PointerEvent).pointerId === pointerId) stop();
  };
  const end = (next: Event) => {
    next.preventDefault();
    next.stopPropagation();
    stop();
  };
  // Escape ends a drag. So do the keys that open a menu, which would open over it.
  const key = (next: KeyboardEvent) => {
    const menu = next.key === "ContextMenu" || (next.shiftKey && next.key === "F10");
    if (dragging && (menu || next.key === "Escape")) {
      end(next);
      if (menu) swallowRelease(next.key);
    }
    // A menu opened before the drag has begun: no drag starts under it.
    else if (menu) stop();
  };
  // The same for a right press. Before the drag has begun its menu opens.
  const other = (next: Event) => (dragging ? end(next) : stop());
  const unwatch = useWorkbench.subscribe(({ layout }) => {
    if (!there(layout, dragged)) stop();
  });
  const stop = () => {
    cancel = undefined;
    unwatch();
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", lost);
    window.removeEventListener("blur", stop);
    window.removeEventListener("keydown", key, true);
    window.removeEventListener("contextmenu", other, true);
    source.removeEventListener("lostpointercapture", lost);
    if (source.hasPointerCapture?.(pointerId)) source.releasePointerCapture?.(pointerId);
    useDrag.setState({}, true);
  };
  cancel = stop;
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", lost);
  window.addEventListener("blur", stop);
  window.addEventListener("keydown", key, true);
  window.addEventListener("contextmenu", other, true);
  source.addEventListener("lostpointercapture", lost);
}
