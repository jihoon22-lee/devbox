import { useMemo, useSyncExternalStore } from "react";
import type { DocKey } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { mainWindow } from "../../shell/mainWindow";
import { movedKey } from "../documents/effects";
import { noteKey, VAULT } from "./notePaths";

/** Favourite and recent notes, kept by this app on this PC only. No note file changes. */
export const MAX_FAVORITES = 200,
  MAX_RECENT = 20,
  MAX_VAULTS = 8;

/** Paths inside the vault, the newest first. */
export interface VaultNotes {
  favorites: string[];
  recent: string[];
}

const KEY = "devbox.notes";
type Vaults = Record<string, VaultNotes>;

/** What could not be written: this window goes on with it. */
let unsaved: string | undefined;
const listeners = new Set<() => void>();

function text(): string | null {
  if (unsaved !== undefined) return unsaved;
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

const paths = (value: unknown, limit: number): string[] =>
  Array.isArray(value)
    ? [...new Set(value.filter((path): path is string => typeof path === "string" && !/^(\.\.|\/)/.test(path)))].slice(
        0,
        limit,
      )
    : [];

/** `null` for a version that is not known: a newer app wrote it, so it is neither read nor written over. */
function parse(raw: string | null): Vaults | null {
  let stored: { version?: unknown; vaults?: unknown } | null = null;
  try {
    stored = JSON.parse(raw ?? "null");
  } catch {
    return {};
  }
  if (stored === null || typeof stored !== "object" || Array.isArray(stored)) return {};
  if (stored.version !== 1) return null;
  const vaults = (typeof stored.vaults === "object" && stored.vaults) || {};
  return Object.fromEntries(
    Object.entries(vaults as Record<string, Partial<VaultNotes> | null>).map(([vault, notes]) => [
      vault,
      { favorites: paths(notes?.favorites, MAX_FAVORITES), recent: paths(notes?.recent, MAX_RECENT) },
    ]),
  );
}

const empty = (): VaultNotes => ({ favorites: [], recent: [] });

/** Reads, changes and writes in one synchronous step, so that what another window wrote stays. */
function change(vault: string, edit: (notes: VaultNotes) => VaultNotes | undefined): void {
  if (!mainWindow()) return;
  const vaults = parse(text());
  if (!vaults) return;
  const next = edit(vaults[vault] ?? empty());
  if (!next) return;
  // The vault just written goes last: the one longest unused is the first to go.
  delete vaults[vault];
  vaults[vault] = next;
  for (const old of Object.keys(vaults).slice(0, -MAX_VAULTS)) delete vaults[old];
  const raw = JSON.stringify({ version: 1, vaults });
  try {
    localStorage.setItem(KEY, raw);
    unsaved = undefined;
  } catch {
    unsaved = raw;
  }
  for (const listener of listeners) listener();
}

export const noteMemory = {
  opened(vault: string, path: string): void {
    change(vault, ({ favorites, recent }) => ({
      favorites,
      recent: [path, ...recent.filter((other) => other !== path)].slice(0, MAX_RECENT),
    }));
  },
  /** `false` when the list is full. */
  favorite(vault: string, path: string, on: boolean): boolean {
    let full = false;
    change(vault, ({ favorites, recent }) => {
      if (favorites.includes(path) === on) return undefined;
      full = on && favorites.length >= MAX_FAVORITES;
      if (full) return undefined;
      return { favorites: on ? [path, ...favorites] : favorites.filter((other) => other !== path), recent };
    });
    return !full;
  },
  forget(vault: string, path: string): void {
    const without = (list: string[]) => list.filter((other) => other !== path);
    change(vault, ({ favorites, recent }) => ({ favorites: without(favorites), recent: without(recent) }));
  },
  /** A file or a whole folder. Applying the same move twice changes nothing more. */
  moved(vault: string, from: DocKey, to: DocKey): void {
    if (from.root !== VAULT || to.root !== VAULT) return;
    let touched = false;
    const follow = (list: string[]) => [
      ...new Set(
        list.map((path) => {
          const next = movedKey(noteKey(path), from, to)?.path;
          if (next === undefined || next === path) return path;
          touched = true;
          return next;
        }),
      ),
    ];
    change(vault, ({ favorites, recent }) => {
      const next = { favorites: follow(favorites), recent: follow(recent) };
      return touched ? next : undefined;
    });
  },
};

function subscribe(listener: () => void) {
  listeners.add(listener);
  window.addEventListener("storage", listener);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", listener);
  };
}

/** Those of the vault in use (`system.info`). Without a known vault there is none and both are empty. */
export function useVaultNotes(): VaultNotes & { vault?: string } {
  // Asked again after a reconnect, which is also how changed notes settings arrive (the daemon restarts).
  const vault = useRpcQuery("system.info", {}, { staleTime: Number.POSITIVE_INFINITY }).data?.notesVaultReal;
  const raw = useSyncExternalStore(subscribe, text);
  return useMemo(() => ({ ...(vault ? { vault, ...(parse(raw)?.[vault] ?? empty()) } : empty()) }), [vault, raw]);
}
