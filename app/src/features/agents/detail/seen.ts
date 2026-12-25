import { create } from "zustand";
import { persist } from "zustand/middleware";
import { safeStorage, stringMap } from "./storage";

const key = (id: string, path: string) => JSON.stringify([id, path]);
const taskOf = (entry: string) => (JSON.parse(entry) as [string, string])[0];
const NAME = "devbox.agentSeen";

function entriesIn(saved: unknown): Record<string, string> {
  return Object.fromEntries(
    Object.entries(stringMap((saved as { entries?: unknown } | null)?.entries)).filter(([entry, sig]) => {
      try {
        const pair: unknown = JSON.parse(entry);
        return (
          Array.isArray(pair) &&
          pair.length === 2 &&
          pair.every((value) => typeof value === "string") &&
          /^sha256:[a-f0-9]{64}$/.test(sig)
        );
      } catch {
        return false;
      }
    }),
  );
}

function latest(): Record<string, string> {
  try {
    const saved = JSON.parse(localStorage.getItem(NAME) ?? "null");
    return entriesIn(saved?.state);
  } catch {
    return { ...useSeen.getState().entries };
  }
}

// Failed writes belong to this window only. Never copy them over another window's newer marks.
const unsaved = new Map<string, string | undefined>();

function apply(entries: Record<string, string>, entry: string, sig?: string) {
  if (sig === undefined) delete entries[entry];
  else entries[entry] = sig;
}

function change(entries: Record<string, string>, keys: string[], sig?: string) {
  for (const entry of keys) apply(entries, entry, sig);
  try {
    localStorage.setItem(NAME, JSON.stringify({ state: { entries }, version: 0 }));
    for (const entry of keys) unsaved.delete(entry);
  } catch {
    for (const entry of keys) unsaved.set(entry, sig);
  }
  for (const [entry, local] of unsaved) apply(entries, entry, local);
  return { entries };
}

export const useSeen = create<{
  entries: Record<string, string>;
  mark: (agentId: string, path: string, sig: string) => void;
  unmark: (agentId: string, path: string) => void;
  isSeen: (agentId: string, path: string, sig: string) => boolean;
}>()(
  persist(
    (set, get) => ({
      entries: {},
      mark: (id, path, sig) => set(change(latest(), [key(id, path)], sig)),
      unmark: (id, path) => set(change(latest(), [key(id, path)])),
      isSeen: (id, path, sig) => get().entries[key(id, path)] === sig,
    }),
    {
      name: NAME,
      // Only change writes, before unsaved marks are applied.
      storage: { ...safeStorage!, setItem: () => {} },
      merge: (saved, current) => ({
        ...current,
        entries: entriesIn(saved),
      }),
    },
  ),
);

export const seenTasks = (): string[] =>
  [...Object.keys(useSeen.getState().entries), ...Object.keys(latest())].map(taskOf);
/** Takes away the marks of these tasks, which name their files. Their records were deleted. */
export function dropSeen(tasks: ReadonlySet<string>): void {
  // Another window may have changed the marks since this one opened.
  const stored = latest();
  const keys = new Set([...Object.keys(stored), ...Object.keys(useSeen.getState().entries), ...unsaved.keys()]);
  const removed = [...keys].filter((entry) => tasks.has(taskOf(entry)));
  if (removed.length) useSeen.setState(change(stored, removed));
}
