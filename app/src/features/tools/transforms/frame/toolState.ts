/**
 * The input and results of the chosen converter. The window has one tools pane, so they are kept here
 * while its tab is hidden, and emptied for another tool, for a new text and when the pane goes away.
 */
import { useState, useSyncExternalStore } from "react";
import { findPane } from "../../../../workbench/layout";
import { usePane } from "../../../../workbench/pane";
import { useWorkbench } from "../../../../workbench/store";

interface Cell {
  current: unknown;
  initial: unknown;
  listeners: Set<() => void>;
  set(next: unknown): void;
  subscribe(changed: () => void): () => void;
}
const kept = new Map<string, Cell>();
let scope: string | undefined;

function empty(next?: string): void {
  scope = next;
  // A tool that is still drawn keeps its own cells; nothing later reads them.
  kept.clear();
}

/** Called while the page renders, so that the tool under it never reads what another one left. */
export function setToolScope(next: string): void {
  if (next !== scope) empty(next);
}

useWorkbench.subscribe((now, before) => {
  if (now.layout !== before.layout && !findPane(now.layout, "page:tools")) empty();
});

function makeCell(initial: unknown): Cell {
  const cell: Cell = {
    current: initial,
    initial,
    listeners: new Set(),
    set(next) {
      const value = typeof next === "function" ? (next as (now: unknown) => unknown)(cell.current) : next;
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

/** Outside the tools pane this is ordinary state. */
export function useToolState<T>(name: string, initial: T | (() => T)): [T, (next: T | ((now: T) => T)) => void] {
  const { key } = usePane();
  const [own] = useState(() => new Map<string, Cell>());
  const cells = key === "page:tools" ? kept : own;
  let cell = cells.get(name);
  if (!cell) {
    cell = makeCell(typeof initial === "function" ? (initial as () => T)() : initial);
    cells.set(name, cell);
  }
  const value = useSyncExternalStore(cell.subscribe, () => cell.current);
  return [value as T, cell.set];
}

/** Whether something kept differs from how it began, also while the tab is hidden. */
export function hasToolInput(): boolean {
  return [...kept.values()].some((cell) => JSON.stringify(cell.current) !== JSON.stringify(cell.initial));
}
