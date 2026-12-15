import { createContext } from "react";
import { create } from "zustand";

// Main-window restoration stores small, independently validated snapshots.
// Existing terminal sessions, recent files and unsaved edits have separate owners.
const prefix = "devbox.workspace.v1.";
const preference = "devbox.workspace.enabled";
const parts = ["panels", "files", "run"] as const;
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
    if (event.key === preference || event.key === null) useWorkspace.setState(initial());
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
  useWorkspace.setState({ enabled, unavailable: false });
  try {
    if (!enabled) {
      for (const part of parts) for (const key of keys(part)) localStorage.removeItem(key);
    }
    localStorage.setItem(preference, String(enabled));
  } catch {
    unavailable();
  }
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
export function writeWorkspace(id: string, part: Part, data: object | undefined) {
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
