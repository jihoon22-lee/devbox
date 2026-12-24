import { create } from "zustand";
import { startedHere } from "../../workbench/input";

/** The definition the address's `task=` named. The run list reads it once and clears it. */
export const useRunReveal = create<{ target?: { projectId: string; task: string; started: () => boolean } }>(
  () => ({}),
);

export function revealRun(projectId: string, task: string): void {
  useRunReveal.setState({ target: { projectId, task, started: startedHere() } });
}
