import { type RefCallback, useCallback, useState, useSyncExternalStore } from "react";
import { paneIds } from "./layout";
import { usePane } from "./pane";
import { useWorkbench } from "./store";

interface Cell<T> {
  current: T;
  listeners: Set<() => void>;
  set(next: T | ((now: T) => T)): void;
  subscribe(changed: () => void): () => void;
}
type Bucket = Map<string, Cell<unknown>>;
/** What each open pane keeps, by pane ID and name. */
const panes = new Map<number, Bucket>();

useWorkbench.subscribe((now, before) => {
  if (now.layout === before.layout || !panes.size) return;
  const open = new Set(now.layout.tabs.flatMap((tab) => paneIds(tab.root)));
  for (const id of panes.keys()) if (!open.has(id)) panes.delete(id);
});

function makeCell<T>(initial: T): Cell<T> {
  const cell: Cell<T> = {
    current: initial,
    listeners: new Set(),
    set(next) {
      const value = typeof next === "function" ? (next as (now: T) => T)(cell.current) : next;
      if (Object.is(value, cell.current)) return;
      cell.current = value;
      for (const changed of cell.listeners) changed();
    },
    subscribe(changed) {
      cell.listeners.add(changed);
      return () => cell.listeners.delete(changed);
    },
  };
  return cell;
}

/** Which kept position an element shows now. */
const positions = new WeakMap<Element, object>();

/** The cell `name` of this pane. Outside a pane it lives and dies with the component. */
function useCell<T>(name: string, initial: () => T): Cell<T> {
  const { id } = usePane();
  const [own] = useState<Bucket>(() => new Map());
  let bucket = id === undefined ? own : panes.get(id);
  if (!bucket) {
    bucket = new Map();
    panes.set(id!, bucket);
  }
  let cell = bucket.get(name) as Cell<T> | undefined;
  if (!cell) {
    cell = makeCell(initial());
    bucket.set(name, cell as Cell<unknown>);
  }
  return cell;
}

export function useKept<T>(name: string, initial: T | (() => T)): [T, (next: T | ((now: T) => T)) => void] {
  const cell = useCell<T>(name, () => (typeof initial === "function" ? (initial as () => T)() : initial));
  const value = useSyncExternalStore(cell.subscribe, () => cell.current);
  return [value, cell.set];
}

export function useKeptRef<T>(name: string, initial: T): { current: T } {
  return useCell(`ref:${name}`, () => initial);
}

export function useKeptScroll(name: string): RefCallback<HTMLElement> {
  const saved = useKeptRef(`scroll:${name}`, 0);
  return useCallback(
    (node: HTMLElement | null) => {
      if (!node) return;
      // Under a new name the offset of the old one must not stay.
      const renamed = positions.has(node) && positions.get(node) !== saved;
      positions.set(node, saved);
      if (renamed) node.scrollTop = 0;
      const start = node.scrollTop;
      let waiting = saved.current > 0;
      let mutations: MutationObserver | undefined;
      let sizes: ResizeObserver | undefined;
      const done = () => {
        waiting = false;
        mutations?.disconnect();
        sizes?.disconnect();
      };
      const restore = () => {
        // Under a scaled display the offset kept at a list's end is up to some px more than the range
        // of the rounded heights. A range that little short will do: the browser stops at the end.
        if (!waiting || node.scrollHeight - node.clientHeight < saved.current - 4) return;
        done();
        node.scrollTop = saved.current;
      };
      const scrolled = () => {
        // With nothing to scroll it is the browser that moved, not the user.
        if (node.scrollHeight <= node.clientHeight) return;
        // Nor is the event of the move above, which arrives later.
        if (waiting && node.scrollTop === start) return;
        done();
        saved.current = node.scrollTop;
      };
      node.addEventListener("scroll", scrolled);
      if (waiting) {
        mutations = new MutationObserver(restore);
        mutations.observe(node, { childList: true, subtree: true, attributes: true, characterData: true });
        if (typeof ResizeObserver !== "undefined") {
          sizes = new ResizeObserver(restore);
          sizes.observe(node);
        }
        restore();
      }
      return () => {
        done();
        node.removeEventListener("scroll", scrolled);
      };
    },
    [saved],
  );
}
