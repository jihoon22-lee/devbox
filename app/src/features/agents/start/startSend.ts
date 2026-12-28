import { RpcError } from "../../../rpc/client";
import type { AgentMode, ChosenSettings, Methods } from "../../../rpc/gen/rpc";
import { resultUncertain } from "../../../rpc/mutationAttempt";
import { rememberedProfile } from "../lastProfile";
import type { StartDraft } from "./startDraft";
import { inProject } from "./startPlace";

/** The tool the form shows for `draft`: the chosen one, else the one remembered for its place. */
export function toolOf(
  options: Methods["agents.profiles"]["result"]["items"],
  draft: StartDraft,
  projects: { id: string }[],
) {
  if (draft.past || draft.handover) return options.find((option) => option.id === draft.profile);
  const project = inProject(draft.kind) ? projects.find((p) => p.id === draft.projectId)?.id : undefined;
  // A remembered tool that was removed since is ignored.
  return (
    options.find((p) => p.id === draft.profile) ??
    options.find((p) => p.id === rememberedProfile(project)) ??
    options[0]
  );
}

/**
 * Keeps the way and its values in the draft while the daemon may have them: after a lost answer the retry is
 * then the same request. An answered refusal made no task, so they are free again.
 */
export async function sendAs<T>(
  record: (patch: Partial<StartDraft>) => void,
  mode: AgentMode,
  settings: ChosenSettings | undefined,
  send: () => Promise<T>,
): Promise<T> {
  record({ sent: mode, sentSettings: settings });
  try {
    return await send();
  } catch (error) {
    if (error instanceof RpcError && !resultUncertain(error)) record({ sent: undefined, sentSettings: undefined });
    throw error;
  }
}
