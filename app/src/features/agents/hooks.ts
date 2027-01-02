import type { RpcError } from "../../rpc/client";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useStartSource } from "../../shell/startSource";
import { usePageVisible } from "../../shell/visibility";
import { usePane } from "../../workbench/pane";
import { useAgentData } from "./AgentData";
import { useDeleted } from "./history/deleted";
import type { AgentTask } from "./model";
import { useAgentsUi } from "./ui";

const STATS_MS = 10_000;

/** The loading pane and the detail must offer the same folder to a new task or terminal. */
export function useTaskSource(
  id: string,
  tasks: readonly AgentTask[],
  detail?: { data: AgentTask | undefined; error: RpcError | null },
) {
  const { active } = usePane();
  const listed = tasks.find((t) => t.id === id);
  const deleted = useDeleted((state) => state.has(id)) || detail?.error?.code === "agents.task_deleted";
  const task = deleted || detail?.error?.code === "agents.not_found" ? undefined : (detail?.data ?? listed);
  // Either read can finish first. An older snapshot cannot restore a removed worktree.
  const folderGone = [listed, detail?.data].some(
    (row) => row?.location === "worktree" && row.state === "closed" && row.closedHow !== "archived",
  );
  useStartSource("page", active && task && !folderGone ? { kind: "folder", path: task.workdir } : undefined);
  return { deleted, task, folderGone };
}

function byTask<T extends { id: string }>(items: T[] | undefined, open: Set<string> | null) {
  const visible = new Map<string, T>();
  for (const item of items ?? []) {
    if (!open || open.has(item.id)) visible.set(item.id, item);
  }
  return visible;
}

export function useAgentsData(scope: "list" | "detail" | { id: string } = "detail") {
  const data = useAgentData();
  const visible = usePageVisible();
  // A detail pane can still display agents.get if the shared list failed.
  const open =
    scope === "list" ? new Set(data.tasks.filter((task) => task.state !== "closed").map((task) => task.id)) : null;
  const showMetrics = !open || open.size > 0;
  const poll = visible && showMetrics;
  const task = typeof scope === "object" ? data.tasks.find((item) => item.id === scope.id) : undefined;
  const terminalTask = task?.terminalId && task.mode === "cli" && task.state !== "closed" ? task.id : undefined;
  const stats = useRpcQuery(
    "agents.git_stats",
    {},
    {
      enabled: poll,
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
      refetchInterval: !poll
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
