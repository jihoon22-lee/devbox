// What a row keeps after it leaves the DOM: one map for each task, in this window's memory only.
import { createContext, useCallback, useContext, useReducer } from "react";

import { type Layout, targetsIn } from "../../../workbench/layout";
import { useWorkbench } from "../../../workbench/store";
import type { Reading } from "./markdown/read";

type Opened = Map<string, unknown>;

/** A bounded set of long answers. Never keep a task's previous versions as more pieces arrive. */
const recent: { opened: Opened; key: string; reading: Reading }[] = [];

export function previousReading(opened: Opened, key: string) {
  return recent.find((item) => item.opened === opened && item.key === key)?.reading;
}

export function rememberReading(opened: Opened, key: string, reading?: Reading) {
  const index = recent.findIndex((item) => item.opened === opened && item.key === key);
  if (index >= 0) recent.splice(index, 1);
  if (reading) {
    recent.unshift({ opened, key, reading });
    if (recent.length > 4) recent.pop();
  }
}

const tasks = new Map<string, Map<string, unknown>>();

export function openedOf(task: string): Map<string, unknown> {
  let opened = tasks.get(task);
  if (!opened) {
    opened = new Map();
    tasks.set(task, opened);
  }
  return opened;
}

export function dropReadings(id: string) {
  const opened = tasks.get(id);
  for (let i = recent.length - 1; i >= 0; i--) if (recent[i]?.opened === opened) recent.splice(i, 1);
}

const conversations = (layout: Layout) =>
  new Set(
    layout.tabs.flatMap(({ root }) =>
      targetsIn(root).flatMap((target) => (target.kind === "agent" ? [target.id] : [])),
    ),
  );

// Hidden tabs have no mounted row to clean up when their last pane closes.
useWorkbench.subscribe(({ layout }, before) => {
  if (layout === before.layout || !recent.length) return;
  const remaining = conversations(layout);
  for (const id of conversations(before.layout)) if (!remaining.has(id)) dropReadings(id);
});

/** For tasks whose records were deleted. */
export function dropOpened(ids: ReadonlySet<string>): void {
  for (const id of ids) {
    dropReadings(id);
    tasks.delete(id);
  }
}

export const OpenedContext = createContext(new Map<string, unknown>());

/** `key` is "<position>:<part>". Setting it draws only the part that uses it. */
export function useOpened<T>(key: string, first: T): [T, (next: T) => void] {
  const opened = useContext(OpenedContext);
  const [, redraw] = useReducer((count: number) => count + 1, 0);
  const set = useCallback(
    (next: T) => {
      opened.set(key, next);
      redraw();
    },
    [opened, key],
  );
  return [opened.has(key) ? (opened.get(key) as T) : first, set];
}
