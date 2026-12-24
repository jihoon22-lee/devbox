import { createContext } from "react";
import { create } from "zustand";

// Main-window restoration stores small, independently validated snapshots.
// Existing terminal sessions, recent files and unsaved edits have separate owners.
const prefix = "devbox.workspace.v1.";
const preference = "devbox.workspace.enabled";
// `files` and `run` are what 1.0.5 wrote: only read now, and removed with the rest.
const parts = ["panels", "files", "run", "views"] as const;
type Part = (typeof parts)[number];
const maxChars = 32_768;
const maxProjects = 64;
const allowed = (id: string) => /^[A-Za-z0-9_-]{1,128}$/.test(id);
const removed = new Set<string>();

function initial() {
  try {
    return { enabled: localStorage.getItem(preference) !== "false", unavailable: false };
  } catch {
    return { enabled: false, unavailable: true };
  }
}
export const useWorkspace = create(initial);
/** The host window keeps its identity when a shortcut changes its route. */
export const WorkspaceOwner = createContext(true);

export function watchWorkspacePreference() {
  const sync = (event: StorageEvent) => {
    if (event.key !== preference) return;
    try {
      // A clear is not consent to recreate the open tabs. Read the latest
      // explicit choice in case multiple changes arrived together.
      const value = localStorage.getItem(preference);
      if (value === "true" || value === "false")
        useWorkspace.setState({ enabled: value === "true", unavailable: false });
    } catch {
      unavailable();
    }
  };
  window.addEventListener("storage", sync);
  return () => window.removeEventListener("storage", sync);
}

function unavailable() {
  if (!useWorkspace.getState().unavailable) useWorkspace.setState({ unavailable: true });
}
function keys(area: Part) {
  const start = prefix + area + ".";
  const matches: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key?.startsWith(start) && allowed(key.slice(start.length))) matches.push(key);
  }
  return matches;
}
export function setWorkspaceEnabled(enabled: boolean) {
  let failed = false;
  try {
    if (!enabled) {
      for (const part of parts) for (const key of keys(part)) localStorage.removeItem(key);
    }
    localStorage.setItem(preference, String(enabled));
  } catch {
    failed = true;
  }
  // Notify owners after the preference is visible to their guarded writes.
  useWorkspace.setState({ enabled, unavailable: failed });
}
export function forgetWorkspace(id: string) {
  if (!allowed(id)) return;
  // A late observer or debounced write must not undo a confirmed removal.
  removed.add(id);
  try {
    for (const part of parts) localStorage.removeItem(prefix + part + "." + id);
  } catch {
    unavailable();
  }
}
function canUse(id: string) {
  if (!useWorkspace.getState().enabled || !allowed(id) || removed.has(id)) return false;
  // A debounced write may run before another window's storage event arrives.
  try {
    return localStorage.getItem(preference) !== "false";
  } catch {
    unavailable();
    return false;
  }
}
function decode(raw: string | null): { at: number; data: unknown } | undefined {
  if (!raw || raw.length > maxChars) return;
  try {
    const row = JSON.parse(raw);
    if (row && typeof row.at === "number" && Number.isSafeInteger(row.at)) return { at: row.at, data: row.data };
  } catch {
    /* Ignore an incomplete or malformed snapshot. */
  }
}
export function readWorkspace(id: string, part: Part): unknown {
  if (!canUse(id)) return;
  try {
    return decode(localStorage.getItem(prefix + part + "." + id))?.data;
  } catch {
    unavailable();
  }
}
export function writeWorkspace(id: string, part: Part, data: object | undefined, mode: "update" | "upsert" = "upsert") {
  if (!canUse(id)) return;
  const key = prefix + part + "." + id;
  try {
    if (data === undefined) {
      localStorage.removeItem(key);
      return;
    }
    const value = JSON.stringify({ at: Date.now(), data });
    if (value.length > maxChars) {
      localStorage.removeItem(key);
      unavailable();
      return;
    }
    const fresh = localStorage.getItem(key) === null;
    if (fresh) {
      if (mode === "update") return;
      const old = keys(part);
      if (old.length >= maxProjects) {
        const sorted = old
          .map((item) => ({ item, at: decode(localStorage.getItem(item))?.at ?? 0 }))
          .sort((a, b) => a.at - b.at);
        for (const entry of sorted.slice(0, old.length - maxProjects + 1)) localStorage.removeItem(entry.item);
      }
    }
    localStorage.setItem(key, value);
  } catch {
    unavailable();
  }
}
