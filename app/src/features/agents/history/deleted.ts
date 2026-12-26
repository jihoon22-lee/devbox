import { create } from "zustand";

/** IDs confirmed by the daemon. A late read, event or storage merge must never restore their contents. */
export const useDeleted = create<ReadonlySet<string>>(() => new Set());
export const wasDeleted = (id: string) => useDeleted.getState().has(id);
export function markDeleted(ids: readonly string[]) {
  useDeleted.setState((previous) => new Set([...previous, ...ids]), true);
}
