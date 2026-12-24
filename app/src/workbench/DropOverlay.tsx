import { type CSSProperties, useLayoutEffect, useRef, useState } from "react";
import { useDrag } from "./drag";
import s from "./workbench.module.css";

/** The part of `base` that `rect` covers, as percentages: the UI scale cancels out. */
function place(base: DOMRect, x: number, y: number, width: number, height: number): CSSProperties {
  return {
    left: `${((x - base.left) / base.width) * 100}%`,
    top: `${((y - base.top) / base.height) * 100}%`,
    width: `${(width / base.width) * 100}%`,
    height: `${(height / base.height) * 100}%`,
  };
}

/** Covers the body while something is dragged, takes the pointer and paints where it would land. */
export function DropOverlay() {
  const { dragged, drop } = useDrag();
  const layer = useRef<HTMLDivElement>(null);
  const [mark, setMark] = useState<CSSProperties>();

  useLayoutEffect(() => {
    const area = layer.current?.parentElement;
    const base = layer.current?.getBoundingClientRect();
    if (!area || !base?.width || !base.height || !drop) return setMark(undefined);
    if ("index" in drop) {
      const tabs = [...area.querySelectorAll("[data-tab-id]")];
      const own =
        dragged && "tab" in dragged ? tabs.findIndex((tab) => tab.getAttribute("data-tab-id") === dragged.tab) : -1;
      // A tab that moves right lands after the tab now at that place.
      const after = drop.index >= tabs.length || (own >= 0 && drop.index > own);
      const tab = tabs[Math.min(drop.index, tabs.length - 1)]?.parentElement?.getBoundingClientRect();
      const seen = area.querySelector('[role="tablist"]')?.getBoundingClientRect();
      if (!tab || !seen) return setMark(undefined);
      // The line stays on the visible part of the row.
      const edge = Math.min(Math.max((after ? tab.right : tab.left) - 1, seen.left), seen.right - 2);
      return setMark(place(base, edge, tab.top, 2, tab.height));
    }
    const pane = [...area.querySelectorAll("[data-pane-target]")].find(
      (node) => node.getAttribute("data-pane-target") === drop.beside,
    );
    const rect = pane?.getBoundingClientRect();
    if (!rect) return setMark(undefined);
    const { x, y, width, height } = rect;
    const half = {
      left: [x, y, width / 2, height],
      right: [x + width / 2, y, width / 2, height],
      up: [x, y, width, height / 2],
      down: [x, y + height / 2, width, height / 2],
    }[drop.edge] as [number, number, number, number];
    setMark(place(base, ...half));
  }, [dragged, drop]);

  if (!dragged) return null;
  return (
    <div ref={layer} className={s.overlay} data-drop-overlay="" aria-hidden="true">
      {mark && <div className={s.drop} data-drop-mark="" style={mark} />}
    </div>
  );
}
