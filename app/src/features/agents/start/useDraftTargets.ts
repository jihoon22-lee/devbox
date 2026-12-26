import { useQueries } from "@tanstack/react-query";
import type { RpcError } from "../../../rpc/client";
import type { AgentsError, ChatSupport, ToolProfile } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { type PairDraft, stepsFor } from "../delegation/pairs";
import { delegationOf, type StartChoice } from "./choices";
import type { StartDraft } from "./startDraft";

/** Re-read each target's description once when this draft becomes active. */
export function useDraftTargets(
  draft: StartDraft,
  profile: ToolProfile | undefined,
  choice: StartChoice,
  support: ChatSupport | undefined,
  linked: boolean,
) {
  const session = useRpcSession();
  const tool = profile?.id ?? "";
  const active = choice.mode === "chat" && draft.delegation?.tool === tool ? draft.delegation : undefined;
  const ids = [...new Set(active?.pairs.map((p) => p.profile))];
  const checks = useQueries({
    queries: ids.map((profile) => {
      const params = { profile, fresh: true };
      return {
        queryKey: ["agents.capabilities", params],
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          session.client.call("agents.capabilities", params, { signal }),
        enabled: session.state === "ready",
        networkMode: "always" as const,
        retry: false,
        staleTime: 0,
        meta: { generation: session.generation },
      };
    }),
  });
  const pairs = active?.pairs.map((pair): PairDraft => {
    const checked = checks[ids.indexOf(pair.profile)];
    const answer = checked?.isSuccess ? checked.data : undefined;
    const value = pair.settings.permission;
    const permission = answer?.state === "ready" ? answer.permissions.find((p) => p.value === value) : undefined;
    if (
      !permission ||
      permission.label !== pair.label ||
      permission.note !== pair.note ||
      stepsFor(answer, value)?.child !== pair.step
    )
      return { ...pair, recheck: "permission" };
    if (pair.place.kind === "project" && (!linked || pair.place.projectId !== draft.projectId))
      return { ...pair, recheck: "project" };
    return pair;
  });
  const checked = { ...draft, delegation: pairs ? { tool, pairs } : undefined };
  return { ...delegationOf(checked, tool, choice, support), checking: checks.some((c) => c.isFetching || c.isPending) };
}

export function refusedTargets(pairs: PairDraft[], error: RpcError) {
  const detail = error.detail as Extract<AgentsError, { code: "agents.pair_invalid" }>["detail"];
  return pairs.map((pair) =>
    pair.name === detail.name ? { ...pair, problem: detail.why, resolved: detail.folder ?? undefined } : pair,
  );
}
