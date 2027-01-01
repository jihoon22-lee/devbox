import { create } from "zustand";
import { activeSource, type StartSource } from "../../shell/startSource";
import { plainInstruction } from "./context/model";
import { type AgentFilter, type AgentTask, DEFAULT_AGENT_FILTER, repeatKind } from "./model";
import type { StartDraft } from "./start/startDraft";

const MAX_DETAIL_TABS = 100;

/** What the new task form starts from. Missing fields keep the form's usual defaults; nothing starts until [시작]. */
export type AgentDraft = { prompt: string } & Partial<Omit<StartDraft, "requestId" | "prompt">>;
/** [같은 지시로 새 작업]: the task's first instruction, place, project and way of running. */
export function repeatDraft(task: AgentTask): AgentDraft {
  return {
    prompt: plainInstruction(task.prompt),
    kind: repeatKind(task),
    projectId: task.projectId,
    mode: task.mode,
    // A folder of its own is made anew; a chosen folder is the same one.
    ...(task.location === "directory" ? { path: task.workdir } : {}),
  };
}
/** The waiting task after the one in the active pane, set while the main window's commands are mounted. */
export const agentCursor: { next?: () => string | undefined; position?: (id: string) => number | null | undefined } =
  {};

export const useAgentsUi = create<{
  creating: boolean;
  draft?: AgentDraft;
  /** The pane that was active when the form was asked for. */
  source?: StartSource | null;
  filter: AgentFilter;
  detailTabs: Record<string, string>;
  /** Without `source` the pane active now; `null`: no active folder. */
  setCreating(creating: boolean, draft?: AgentDraft, source?: StartSource | null): void;
  setFilter(patch: Partial<AgentFilter>): void;
  resetFilter(): void;
  setDetailTab(id: string, tab: string): void;
}>((set) => ({
  creating: false,
  filter: DEFAULT_AGENT_FILTER,
  detailTabs: {},
  setCreating: (creating, draft, source) =>
    set({
      creating,
      draft: creating ? draft : undefined,
      source: !creating ? undefined : source === undefined ? (activeSource() ?? null) : source,
    }),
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
