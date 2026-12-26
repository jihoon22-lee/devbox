// What a row keeps after it leaves the DOM: one map for each task, in this window's memory only.
import { createContext, useCallback, useContext, useReducer } from "react";

const tasks = new Map<string, Map<string, unknown>>();

export function openedOf(task: string): Map<string, unknown> {
  let opened = tasks.get(task);
  if (!opened) {
    opened = new Map();
    tasks.set(task, opened);
  }
  return opened;
}

/** For tasks whose records were deleted. */
export function dropOpened(ids: ReadonlySet<string>): void {
  for (const id of ids) tasks.delete(id);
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
