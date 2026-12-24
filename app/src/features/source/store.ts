import { create } from "zustand";
import type { DocKey } from "../../rpc/gen/rpc";
import { keyId } from "../documents/offlineJournal";
import { type CodeLocation, toDocKey, validCodeKey } from "./editor/location";

interface SourceState {
  recent: DocKey[];
  /** The line a file is to move to, until its editor has done so. */
  locations: Record<string, CodeLocation & { request: number }>;
  /** Panes that ask for the disk state before they claim their file, and how often the user asked again. */
  checks: Record<string, number>;
  quickOpen: boolean;
}
function recentFiles(): DocKey[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem("devbox.source.recent") ?? "[]");
    return Array.isArray(value) ? value.filter(validCodeKey).slice(0, 100).map(toDocKey) : [];
  } catch {
    return [];
  }
}
export const useSource = create<SourceState>(() => ({
  recent: recentFiles(),
  locations: {},
  checks: {},
  quickOpen: false,
}));

export function saveRecent(recent: DocKey[]): void {
  useSource.setState({ recent });
  try {
    localStorage.setItem("devbox.source.recent", JSON.stringify(recent));
  } catch {
    /* Still kept in memory. */
  }
}
export function noteRecent(file: DocKey): void {
  const key = toDocKey(file);
  const others = useSource.getState().recent.filter((known) => keyId(known) !== keyId(key));
  saveRecent([key, ...others].slice(0, 100));
}

export function consumedLocation(id: string, request: number) {
  const current = useSource.getState().locations;
  if (current[id]?.request !== request) return;
  const { [id]: _applied, ...locations } = current;
  useSource.setState({ locations });
}
