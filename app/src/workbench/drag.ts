import type { PointerEvent as ReactPointerEvent } from "react";
import { create } from "zustand";
import { type Edge, findPane, type Layout } from "./layout";
import { type Moved, moved, moveTo, type Place } from "./menus";
import { followPress } from "./press";
import { useWorkbench } from "./store";

export type Dragged = Moved;
export type Drop = Place;
/** The drag under way. Both are absent when there is none; `drop` also where nothing would change. */
export const useDrag = create<{ dragged?: Dragged; drop?: Drop }>(() => ({}));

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

/** Follows a press on a tab or a pane head. Pointer events: a shell or a frame would take an HTML drag first. */
export function beginDrag(event: ReactPointerEvent<HTMLElement>, dragged: Dragged): void {
  if (event.button !== 0) return;
  cancel?.();
  const source = event.currentTarget;
  const area = source.closest("[data-workbench]");
  if (!area) return;
  let drop: Drop | undefined;
  const unwatch = useWorkbench.subscribe(({ layout }) => {
    if (!there(layout, dragged)) stop();
  });
  const stop = followPress(event, {
    move(x, y) {
      useDrag.setState({ dragged, drop: dropAt(area, dragged, x, y) }, true);
    },
    drop(x, y) {
      drop = dropAt(area, dragged, x, y);
    },
    end() {
      cancel = undefined;
      unwatch();
      useDrag.setState({}, true);
      if (drop) moveTo(dragged, drop);
    },
  });
  cancel = stop;
}
