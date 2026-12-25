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

function latest() {
  try {
    const saved = JSON.parse(localStorage.getItem(NAME) ?? "null");
    return entriesIn(saved?.state);
  } catch {
    return useSeen.getState().entries;
  }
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
      mark: (id, path, sig) => set({ entries: { ...get().entries, [key(id, path)]: sig } }),
      unmark: (id, path) =>
        set((state) => {
          const entries = { ...state.entries };
          delete entries[key(id, path)];
          return { entries };
        }),
      isSeen: (id, path, sig) => get().entries[key(id, path)] === sig,
    }),
    {
      name: NAME,
      storage: safeStorage,
      partialize: (state) => ({ entries: state.entries }),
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
  const all = Object.entries(latest());
  const removed = (entry: string) => tasks.has(taskOf(entry));
  const others = all.filter(([entry]) => !removed(entry));
  if (others.length < all.length || Object.keys(useSeen.getState().entries).some(removed)) {
    useSeen.setState({ entries: Object.fromEntries(others) });
  }
}
