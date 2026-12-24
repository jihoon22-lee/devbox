import { RpcError } from "../../../rpc/client";
import type { AgentMode, Methods } from "../../../rpc/gen/rpc";
import { rememberedProfile } from "../lastProfile";
import type { StartDraft } from "./startDraft";
import { inProject } from "./startPlace";

/** The tool the form shows for `draft`: the chosen one, else the one remembered for its place. */
export function toolOf(
  options: Methods["agents.profiles"]["result"]["items"],
  draft: StartDraft,
  projects: { id: string }[],
) {
  const project = inProject(draft.kind) ? projects.find((p) => p.id === draft.projectId)?.id : undefined;
  // A remembered tool that was removed since is ignored.
  return (
    options.find((p) => p.id === draft.profile) ??
    options.find((p) => p.id === rememberedProfile(project)) ??
    options[0]
  );
}

/**
 * Keeps the way in the draft while the daemon may have it: after a lost answer the retry is then the
 * same request. An answered refusal made no task, so the way is free again.
 */
export async function sendAs<T>(
  record: (patch: Partial<StartDraft>) => void,
  mode: AgentMode,
  send: () => Promise<T>,
): Promise<T> {
  record({ sent: mode });
  try {
    return await send();
  } catch (error) {
    if (error instanceof RpcError && error.code !== "connection_lost") record({ sent: undefined });
    throw error;
  }
}
