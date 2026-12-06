import type { Run } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { useAgentData } from "./AgentData";
export function useAgentsData() {
  const data = useAgentData();
  const visible = usePageVisible();
  const stats = useRpcQuery(
    "agents.git_stats",
    {},
    { enabled: visible, staleTime: 0, refetchInterval: visible ? 10_000 : false, refetchIntervalInBackground: true },
  );
  const resources = useRpcQuery(
    "agents.resources",
    {},
    { enabled: visible, staleTime: 0, refetchInterval: visible ? 3_000 : false, refetchIntervalInBackground: true },
  );
  const testRuns = useRpcQuery("runtime.runs", { projectId: null, limit: 100 }, { enabled: visible });
  useTopicInvalidation("runtime.changed", [["runtime.runs", { projectId: null, limit: 100 }]]);
  const latestTests = new Map<string, Run>();
  for (const run of testRuns.data?.items ?? []) {
    if (run.kind !== "agentTest" || !run.agentId) continue;
    const prev = latestTests.get(run.agentId);
    if (!prev || run.startedMs > prev.startedMs) latestTests.set(run.agentId, run);
  }
  return {
    ...data,
    stats: new Map((stats.data?.items ?? []).map((item) => [item.id, item])),
    resources: new Map((resources.data?.items ?? []).map((item) => [item.id, item])),
    latestTests,
    statsError: stats.error,
    resourcesError: resources.error,
  };
}
