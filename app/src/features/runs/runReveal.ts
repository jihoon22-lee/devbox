import { create } from "zustand";
import type { RunOwner } from "../../rpc/gen/rpc";
import { startedHere } from "../../workbench/input";

/** The definition the address's `task=` named. The run list reads it once and clears it. */
export const useRunReveal = create<{ target?: { owner: RunOwner; id: string; started: () => boolean } }>(() => ({}));

export function revealRun(owner: RunOwner, id: string): void {
  useRunReveal.setState({ target: { owner, id, started: startedHere() } });
}
