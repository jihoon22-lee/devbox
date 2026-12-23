import type { Dir, Edge, Pane } from "./layout";
import { type Target, targetKey } from "./target";

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}
export interface PaneBox {
  id: number;
  key: string;
  target: Target;
  rect: Rect;
}
/** `rect` is the whole box the split divides. */
export interface HandleBox {
  path: ("a" | "b")[];
  dir: Dir;
  ratio: number;
  rect: Rect;
}

/** The places of a tab's panes and dividers within a box of 0 to 1. */
export function rectsOf(root: Pane): { panes: PaneBox[]; handles: HandleBox[] } {
  const panes: PaneBox[] = [];
  const handles: HandleBox[] = [];
  const walk = (pane: Pane, rect: Rect, path: ("a" | "b")[]) => {
    if (pane.kind === "leaf") {
      panes.push({ id: pane.id, key: targetKey(pane.target), target: pane.target, rect });
      return;
    }
    const { dir, ratio } = pane;
    handles.push({ path, dir, ratio, rect });
    const row = dir === "row";
    const first = (row ? rect.width : rect.height) * ratio;
    walk(pane.a, row ? { ...rect, width: first } : { ...rect, height: first }, [...path, "a"]);
    walk(
      pane.b,
      row
        ? { ...rect, x: rect.x + first, width: rect.width - first }
        : { ...rect, y: rect.y + first, height: rect.height - first },
      [...path, "b"],
    );
  };
  walk(root, { x: 0, y: 0, width: 1, height: 1 }, []);
  return { panes, handles };
}

// Sums of ratios differ in the last bits from the edges they should meet.
const EPSILON = 1e-9;

/** The pane across `edge` that shares the longest stretch with `key`; of equals, the upper or left one. */
export function paneToward(root: Pane, key: string, edge: Edge): string | undefined {
  const { panes } = rectsOf(root);
  const from = panes.find((pane) => pane.key === key)?.rect;
  if (!from) return;
  const sideways = edge === "left" || edge === "right";
  const across = (rect: Rect) => (sideways ? [rect.x, rect.width] : [rect.y, rect.height]) as [number, number];
  const along = (rect: Rect) => (sideways ? [rect.y, rect.height] : [rect.x, rect.width]) as [number, number];
  const [start, size] = across(from);
  const [low, length] = along(from);
  let best: { key: string; overlap: number; at: number } | undefined;
  for (const pane of panes) {
    const [otherStart, otherSize] = across(pane.rect);
    const gap = edge === "right" || edge === "down" ? otherStart - (start + size) : otherStart + otherSize - start;
    const [at, extent] = along(pane.rect);
    const overlap = Math.min(low + length, at + extent) - Math.max(low, at);
    if (Math.abs(gap) > EPSILON || overlap <= EPSILON) continue;
    const longer = !best || overlap > best.overlap + EPSILON;
    if (longer || (overlap > best!.overlap - EPSILON && at < best!.at)) best = { key: pane.key, overlap, at };
  }
  return best?.key;
}

/** The side of `box` nearest to `point`. */
export function edgeAt(point: { x: number; y: number }, box: Rect): Edge {
  const distances: [Edge, number][] = [
    ["left", point.x - box.x],
    ["right", box.x + box.width - point.x],
    ["up", point.y - box.y],
    ["down", box.y + box.height - point.y],
  ];
  return distances.reduce((nearest, next) => (next[1] < nearest[1] ? next : nearest))[0];
}

/** The ratio a drag gives: neither side gets shorter than `min`, unless both cannot fit. */
export function dragRatio(offset: number, length: number, min: number): number {
  const kept = length >= 2 * min ? Math.max(min, Math.min(length - min, offset)) : offset;
  return kept / length;
}
