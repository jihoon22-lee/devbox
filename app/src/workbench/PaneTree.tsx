import { type CSSProperties, useMemo } from "react";
import { useResize } from "../ui/useResize";
import { dragRatio, type HandleBox, type Rect, rectsOf } from "./geometry";
import type { PaneKinds } from "./kinds";
import type { Label } from "./labels";
import { setRatio, type Tab } from "./layout";
import { PaneFrame } from "./PaneFrame";
import { changeLayout } from "./store";
import s from "./workbench.module.css";

const percent = (part: number) => `${part * 100}%`;
/** A pane leaves half of the 4px divider free on each side it shares. */
function paneStyle({ x, y, width, height }: Rect): CSSProperties {
  const left = x > 0 ? 2 : 0;
  const top = y > 0 ? 2 : 0;
  const right = x + width < 1 - 1e-9 ? 2 : 0;
  const bottom = y + height < 1 - 1e-9 ? 2 : 0;
  return {
    left: `calc(${percent(x)} + ${left}px)`,
    top: `calc(${percent(y)} + ${top}px)`,
    width: `calc(${percent(width)} - ${left + right}px)`,
    height: `calc(${percent(height)} - ${top + bottom}px)`,
  };
}

function Handle({ tabId, path, dir, ratio, rect }: HandleBox & { tabId: string }) {
  const row = dir === "row";
  const set = (next: number) => changeLayout((layout) => setRatio(layout, tabId, path, next));
  // `useResize` keeps the element of the pointer down, which gives the box even after a redraw.
  let box: HTMLElement | null = null;
  const drag = useResize((_start, current) => {
    if (!box) return;
    const bounds = box.getBoundingClientRect();
    const size = row ? bounds.width : bounds.height;
    const length = size * (row ? rect.width : rect.height);
    if (!(length > 0)) return;
    const offset = row ? current.x - bounds.left - rect.x * size : current.y - bounds.top - rect.y * size;
    // Under a UI zoom the screen's pixels are not the page's.
    const scale = size / ((row ? box.offsetWidth : box.offsetHeight) || size);
    // The pane itself keeps 240 by 120: 2px of each side go to the divider.
    set(dragRatio(offset, length, (row ? 242 : 122) * scale));
  });
  const at = row ? rect.x + rect.width * ratio : rect.y + rect.height * ratio;
  return (
    <div
      role="separator"
      aria-label={row ? "칸 너비" : "칸 높이"}
      aria-orientation={row ? "vertical" : "horizontal"}
      aria-valuemin={15}
      aria-valuemax={85}
      aria-valuenow={Math.round(ratio * 100)}
      tabIndex={0}
      className={s.handle}
      data-dir={dir}
      style={
        row
          ? { left: `calc(${percent(at)} - 2px)`, top: percent(rect.y), height: percent(rect.height) }
          : { top: `calc(${percent(at)} - 2px)`, left: percent(rect.x), width: percent(rect.width) }
      }
      onPointerDown={(event) => {
        box = event.currentTarget.parentElement;
        drag(event);
      }}
      onKeyDown={(event) => {
        const next =
          event.key === "Home"
            ? 0.15
            : event.key === "End"
              ? 0.85
              : event.key === (row ? "ArrowLeft" : "ArrowUp")
                ? ratio - 0.05
                : event.key === (row ? "ArrowRight" : "ArrowDown")
                  ? ratio + 0.05
                  : undefined;
        if (next === undefined) return;
        event.preventDefault();
        set(next);
      }}
    />
  );
}

/**
 * The panes of one tab side by side under one parent, in the order they were opened. A split, a move
 * or a merge only changes their places: no pane is mounted again and no DOM node moves.
 */
export function PaneTree({ tab, kinds, labels }: { tab: Tab; kinds: PaneKinds; labels: Map<string, Label> }) {
  const { panes, handles } = useMemo(() => rectsOf(tab.root), [tab.root]);
  return (
    <>
      {panes
        .toSorted((a, b) => a.id - b.id)
        .map((pane) => (
          <PaneFrame
            key={pane.id}
            paneKey={pane.key}
            id={pane.id}
            target={pane.target}
            kinds={kinds}
            label={labels.get(pane.key)!}
            active={pane.key === tab.focused}
            header={panes.length > 1}
            style={paneStyle(pane.rect)}
          />
        ))}
      {handles.map((handle) => (
        <Handle key={handle.path.join("") || "root"} tabId={tab.id} {...handle} />
      ))}
    </>
  );
}
