import { create } from "zustand";
import { type AgentFilter, DEFAULT_AGENT_FILTER } from "./model";

const MAX_DETAIL_TABS = 100;

/** What the new task form starts from. Missing fields keep the form's usual defaults; nothing starts until [시작]. */
export interface AgentDraft {
  prompt: string;
  truncated?: boolean;
  title?: string;
  /** One no longer registered when the form opens gives way to the usual default project. */
  projectId?: string;
  baseBranch?: string;
  worktree?: boolean;
}
export const useAgentsUi = create<{
  creating: boolean;
  draft?: AgentDraft;
  filter: AgentFilter;
  detailTabs: Record<string, string>;
  setCreating(creating: boolean, draft?: AgentDraft): void;
  setFilter(patch: Partial<AgentFilter>): void;
  resetFilter(): void;
  setDetailTab(id: string, tab: string): void;
}>((set) => ({
  creating: false,
  filter: DEFAULT_AGENT_FILTER,
  detailTabs: {},
  setCreating: (creating, draft) => set({ creating, draft: creating ? draft : undefined }),
  setFilter: (patch) => set((state) => ({ filter: { ...state.filter, ...patch } })),
  resetFilter: () => set({ filter: DEFAULT_AGENT_FILTER }),
  setDetailTab: (id, tab) =>
    set((state) => {
      if (state.detailTabs[id] === tab) return state;
      const next: Record<string, string> = { ...state.detailTabs };
      delete next[id];
      next[id] = tab;
      const keys = Object.keys(next);
      while (keys.length > MAX_DETAIL_TABS) {
        const oldest = keys.shift();
        if (oldest !== undefined) delete next[oldest];
      }
      return { detailTabs: next };
    }),
}));
