import { create } from "zustand";
import { openTarget, type Show } from "../../workbench/open";
import type { SourceSelection } from "./ChangesList";
import { useSource } from "./store";

export type GitPanel = "editor" | "diff" | "log" | "blame" | "cleanup" | "deps";

/** The panel and change chosen in each project, and what was typed and not sent yet. In memory only. */
export interface GitToolsState {
  panel: GitPanel;
  selected?: SourceSelection;
  /** Kept together: a message without its amend choice would make a new commit. */
  commit: { message: string; amend: boolean; push: boolean };
  branchName: string;
  stashMessage: string;
}

export const emptyGitTools: Readonly<GitToolsState> = {
  panel: "editor",
  commit: { message: "", amend: false, push: false },
  branchName: "",
  stashMessage: "",
};

export const useGitTools = create<{
  byProject: Record<string, GitToolsState>;
  update(projectId: string, patch: Partial<GitToolsState>): void;
}>((set, get) => ({
  byProject: {},
  update(projectId, patch) {
    const { byProject } = get();
    set({ byProject: { ...byProject, [projectId]: { ...emptyGitTools, ...byProject[projectId], ...patch } } });
  },
}));

const gitTools = (projectId: string) => useGitTools.getState().byProject[projectId] ?? emptyGitTools;

export function editCommit(projectId: string, patch: Partial<GitToolsState["commit"]>): void {
  useGitTools.getState().update(projectId, { commit: { ...gitTools(projectId).commit, ...patch } });
}

// Each of these empties only what was sent: what was typed while the request ran stays.
export function committed(projectId: string, message: string): void {
  if (gitTools(projectId).commit.message === message) editCommit(projectId, { message: "", amend: false });
}
export function sent(projectId: string, field: "branchName" | "stashMessage", value: string): void {
  if (gitTools(projectId)[field] === value) useGitTools.getState().update(projectId, { [field]: "" });
}

/** A choice of panel also ends a quick open that still waits to show the editor. */
export function choosePanel(projectId: string, choose: Partial<Pick<GitToolsState, "panel" | "selected">>): void {
  if (choose.panel && useSource.getState().reveal?.root === `project:${projectId}`)
    useSource.setState({ reveal: undefined });
  useGitTools.getState().update(projectId, choose);
}

/** Chooses a panel and a change, and opens that project's Git tools pane. `false` over a limit. */
export function openGitTools(
  projectId: string,
  choose?: { panel?: GitPanel; selected?: SourceSelection },
  options?: { place?: "tab" | "preview"; show?: Show },
): boolean {
  if (!openTarget({ kind: "source", projectId }, options)) return false;
  if (choose) choosePanel(projectId, choose);
  return true;
}

/** A row of the list: one press previews and leaves the focus there, two keep the tab and take it. */
export const rowPlace = (twice: boolean) => (twice ? {} : ({ place: "preview", show: "visible" } as const));
