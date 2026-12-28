import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { useAgentData } from "./AgentData";

function byTask<T extends { id: string }>(items: T[] | undefined, open: Set<string> | null) {
  const visible = new Map<string, T>();
  for (const item of items ?? []) {
    if (!open || open.has(item.id)) visible.set(item.id, item);
  }
  return visible;
}

export function useAgentsData(scope: "list" | "detail" = "detail") {
  const data = useAgentData();
  const visible = usePageVisible();
  // A detail pane can still display agents.get if the shared list failed.
  const open =
    scope === "list" ? new Set(data.tasks.filter((task) => task.state !== "closed").map((task) => task.id)) : null;
  const showMetrics = !open || open.size > 0;
  const poll = visible && showMetrics;
  const stats = useRpcQuery(
    "agents.git_stats",
    {},
    { enabled: poll, staleTime: 0, refetchInterval: poll ? 10_000 : false, refetchIntervalInBackground: true },
  );
  const resources = useRpcQuery(
    "agents.resources",
    {},
    { enabled: poll, staleTime: 0, refetchInterval: poll ? 3_000 : false, refetchIntervalInBackground: true },
  );
  useTopicInvalidation("runtime.changed", [["runtime.runs", { limit: 1 }]]);
  return {
    ...data,
    stats: byTask(stats.data?.items, open),
    resources: byTask(resources.data?.items, open),
    statsError: showMetrics ? stats.error : null,
    resourcesError: showMetrics ? resources.error : null,
  };
}
