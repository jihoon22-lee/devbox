import { create } from "zustand";
import type { OverviewGroup, OverviewState } from "../../rpc/gen/rpc";

export interface RunFilter {
  text: string;
  state: "" | OverviewState;
  kind: "" | OverviewGroup | "container" | "unit";
}
const none: RunFilter = { text: "", state: "", kind: "" };

/** Kept in memory only, for every scope. */
export const useRunFilters = create<RunFilter & { set(patch: Partial<RunFilter>): void; clear(): void }>()((set) => ({
  ...none,
  set: (patch) => set(patch),
  clear: () => set(none),
}));

const keySet = () =>
  create<{ keys: ReadonlySet<string>; toggle(key: string): void }>()((set) => ({
    keys: new Set(),
    toggle: (key) =>
      set(({ keys }) => {
        const next = new Set(keys);
        if (!next.delete(key)) next.add(key);
        return { keys: next };
      }),
  }));

/** The rows whose other runs are shown, by `rowKey`: they stay open across scopes. */
export const useExpandedRows = keySet();
/** The container groups the user folded: they stay folded across scopes. */
export const useFoldedGroups = keySet();
/** The container lists that start folded and the user opened: they stay open across scopes. */
export const useOpenedGroups = keySet();
