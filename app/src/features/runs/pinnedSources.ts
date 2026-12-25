import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import type { LogSource } from "../../rpc/gen/rpc";
import type { Scope } from "../projects/store";
import { sourceKey } from "./model";

/** Each project keeps its own list; all and unlinked share `personal`. */
export type PinOwner = "personal" | `project:${string}`;
export const scopeOwner = (scope: Scope): PinOwner => (scope.kind === "project" ? `project:${scope.id}` : "personal");

type ByOwner = Partial<Record<PinOwner, LogSource[]>>;
interface PinnedSources {
  byOwner: ByOwner;
  set(owner: PinOwner, sources: LogSource[]): void;
  clear(owner: PinOwner): void;
}
const KEY = "devbox.pinnedLogSources.v2";
/** Lists by project ID, from before there were owners. */
const OLD_KEY = "devbox.pinnedLogSources";
const isOwner = (owner: string): owner is PinOwner => owner === "personal" || owner.startsWith("project:");
function readSources(value: unknown): LogSource[] {
  if (!Array.isArray(value)) return [];
  const sources = new Map<string, LogSource>();
  for (const item of value) {
    if (!item || typeof item !== "object") continue;
    const id =
      item.kind === "run" ? item.runId : item.kind === "file" ? item.path : item.kind === "container" ? item.id : null;
    if (typeof id !== "string" || !id.trim()) continue;
    const source: LogSource =
      item.kind === "run"
        ? { kind: "run", runId: id }
        : item.kind === "file"
          ? { kind: "file", path: id }
          : { kind: "container", id };
    sources.set(sourceKey(source), source);
    if (sources.size === 8) break;
  }
  return [...sources.values()];
}
/** The valid lists of a saved value; `owner` says whose each key is. */
function readLists(value: unknown, owner: (key: string) => string): ByOwner {
  const lists: ByOwner = {};
  if (!value || typeof value !== "object") return lists;
  for (const [key, list] of Object.entries(value)) {
    const name = owner(key);
    const sources = readSources(list);
    if (isOwner(name) && sources.length) lists[name] = sources;
  }
  return lists;
}

/** The old lists as the new saved text. The old key goes only once the new one is written. */
function moveOldPins(): string | null {
  const old = localStorage.getItem(OLD_KEY);
  if (old === null) return null;
  const byOwner = readLists(JSON.parse(old)?.state?.byProject, (id) => `project:${id}`);
  const moved = JSON.stringify({ state: { byOwner }, version: 0 });
  try {
    localStorage.setItem(KEY, moved);
    localStorage.removeItem(OLD_KEY);
  } catch {
    /* Moved again next time. */
  }
  return moved;
}

const storage = createJSONStorage<{ byOwner: ByOwner }>(() => ({
  getItem: (key) => {
    try {
      return localStorage.getItem(key) ?? moveOldPins();
    } catch {
      return null;
    }
  },
  setItem: (key, value) => {
    try {
      localStorage.setItem(key, value);
    } catch {
      /* Pins still work in memory. */
    }
  },
  removeItem: (key) => {
    try {
      localStorage.removeItem(key);
    } catch {
      /* Storage may be blocked. */
    }
  },
}));
export function createPinnedLogSourcesStore() {
  return create<PinnedSources>()(
    persist(
      (set) => ({
        byOwner: {},
        set: (owner, sources) =>
          set((state) => {
            const next = readSources(sources);
            const byOwner = { ...state.byOwner };
            if (next.length) byOwner[owner] = next;
            else delete byOwner[owner];
            return { byOwner };
          }),
        clear: (owner) =>
          set((state) => {
            const byOwner = { ...state.byOwner };
            delete byOwner[owner];
            return { byOwner };
          }),
      }),
      {
        name: KEY,
        storage,
        partialize: ({ byOwner }) => ({ byOwner }),
        merge: (saved, current) => ({
          ...current,
          byOwner: readLists((saved as { byOwner?: unknown } | undefined)?.byOwner, (owner) => owner),
        }),
      },
    ),
  );
}
export const usePinnedLogSources = createPinnedLogSourcesStore();
