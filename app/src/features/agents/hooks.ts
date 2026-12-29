import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { useAgentData } from "./AgentData";
import { useAgentsUi } from "./ui";

const STATS_MS = 10_000;

export function useAgentsData(pane?: { id: string }) {
  const data = useAgentData();
  const visible = usePageVisible();
  const task = pane && data.tasks.find((item) => item.id === pane.id);
  const terminalTask = task?.terminalId && task.mode === "cli" && task.state !== "closed" ? task.id : undefined;
  const stats = useRpcQuery(
    "agents.git_stats",
    {},
    {
      enabled: visible,
      staleTime: 0,
      // A recent behind count for this terminal avoids diffing every open task again.
      // Keep the query stale so re-enabling it after the window was hidden still refreshes it.
      refetchOnMount: ({ state }) => {
        if (!terminalTask || state.status !== "success" || state.isInvalidated) return true;
        if ((useAgentsUi.getState().detailTabs[terminalTask] ?? "terminal") !== "terminal") return true;
        const age = Date.now() - state.dataUpdatedAt;
        return age < 0 || age >= STATS_MS || !state.data?.items.some((item) => item.id === terminalTask);
      },
      // Returning several times within one poll must not postpone its deadline.
      refetchInterval: !visible
        ? false
        : ({ state }) => {
            if (!terminalTask || state.status !== "success" || state.fetchStatus !== "idle") return STATS_MS;
            return Math.max(1, STATS_MS - Math.max(0, Date.now() - state.dataUpdatedAt));
          },
      refetchIntervalInBackground: true,
    },
  );
  const resources = useRpcQuery(
    "agents.resources",
    {},
    { enabled: visible, staleTime: 0, refetchInterval: visible ? 3_000 : false, refetchIntervalInBackground: true },
  );
  useTopicInvalidation("runtime.changed", [["runtime.runs", { limit: 1 }]]);
  return {
    ...data,
    stats: new Map((stats.data?.items ?? []).map((item) => [item.id, item])),
    resources: new Map((resources.data?.items ?? []).map((item) => [item.id, item])),
    statsError: stats.error,
    resourcesError: resources.error,
  };
}
