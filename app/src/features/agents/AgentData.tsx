import { type Query, type QueryKey, queryOptions } from "@tanstack/react-query";
import { createContext, type ReactNode, useContext, useEffect, useMemo, useState } from "react";
import type { RpcError } from "../../rpc/client";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc, type useRpcSession } from "../../rpc/RpcProvider";
import { shareByRevision } from "../../rpc/revisions";
import { usePageVisible } from "../../shell/visibility";
import { watchChatActivation } from "./chat/chatActivation";
import { forgetEnded } from "./chat/forgetEnded";
import { useDeleted } from "./history/deleted";
import { useForget } from "./history/useForget";
import { withInbox } from "./inbox";
import {
  type AgentTask,
  attentionCount,
  groupByUrgency,
  hookless,
  hookMissing,
  isChat,
  type ToolProfile,
} from "./model";

// The tab title and the detail can mount in either order. A late observer must not
// erase a missing-task result. At fetch time the joining observer is already counted.
function readTaskOnMount(query: Query<AgentTask, RpcError>) {
  const code = query.state.error?.code;
  return query.getObserversCount() <= 1 || (code !== "agents.not_found" && code !== "agents.task_deleted");
}

export function taskQuery({ client, state, generation }: ReturnType<typeof useRpcSession>, id: string) {
  return queryOptions<AgentTask, RpcError>({
    queryKey: ["agents.get", { id }],
    queryFn: ({ signal }) => client.call("agents.get", { id }, { signal }),
    enabled: state === "ready",
    meta: { generation },
    networkMode: "always",
    structuralSharing: shareByRevision,
    retry: false,
    retryOnMount: readTaskOnMount,
    refetchOnMount: readTaskOnMount,
  });
}

export const AGENT_KEYS = [
  ["agents.list", { includeClosedHours: 24 }],
  ["agents.attention"],
  ["agents.git_stats", {}],
  ["agents.get"],
  ["agents.changes"],
  ["agents.rebase_status"],
  ["agents.commits"],
  ["agents.patch"],
  ["agents.usage"],
  ["agents.discard_check"],
  ["agents.past"],
  ["agents.delegation"],
];

/** Query keys scoped to a single agent task mutation, avoiding cross-task cache wipes. */
export function agentTaskKeys(id: string): QueryKey[] {
  return [
    ["agents.list", { includeClosedHours: 24 }],
    ["agents.attention"],
    ["agents.git_stats", {}],
    ["agents.get", { id }],
    ["agents.changes", { id }],
    ["agents.rebase_status", { id }],
    ["agents.commits", { id }],
    ["agents.patch", { id }],
    ["agents.usage", { id }],
    ["agents.discard_check", { id }],
  ];
}

const HOOK_WINDOW_MS = 90_000;
const CLOSED_WINDOW_MS = 24 * 3600_000;

function nextDeadlineMs(tasks: AgentTask[], profiles: ToolProfile[], nowMs: number): number | null {
  const hooks = new Map(profiles.map((p) => [p.id, p.hooks]));
  let earliest = Number.POSITIVE_INFINITY;
  for (const t of tasks) {
    const until = t.inbox?.untilMs;
    if (until && until > nowMs && until < earliest) earliest = until;
    if (t.state === "closed") {
      const expires = (t.closedMs ?? t.updatedMs) + CLOSED_WINDOW_MS;
      if (expires > nowMs && expires < earliest) earliest = expires;
      continue;
    }
    if (t.state !== "running" || isChat(t)) continue;
    const kind = hooks.get(t.profile);
    if (hookless(kind, t)) continue;
    let since: number | undefined;
    if (kind === "pi") {
      if (t.startingSinceMs !== null) since = t.startingSinceMs;
    } else if (!t.sessionId) {
      if (kind === "antigravity") {
        since = t.firstInstruction?.delivery === "delivered" ? t.firstInstruction.atMs : t.followUps[0]?.atMs;
      } else if (kind === "claude" || (kind !== undefined && kind !== "none" && t.prompt.trim() !== "")) {
        since = t.createdMs;
      }
    }
    if (since !== undefined) {
      const deadline = since + HOOK_WINDOW_MS + 1;
      if (deadline > nowMs && deadline < earliest) earliest = deadline;
    }
  }
  return Number.isFinite(earliest) ? earliest : null;
}

const Context = createContext<ReturnType<typeof useSharedAgents> | null>(null);
function useSharedAgents(startOnReady: boolean) {
  const list = useRpcQuery("agents.list", { includeClosedHours: 24 }, { startOnReady });
  const inbox = useRpcQuery(
    "agents.attention",
    { includeClosedHours: null },
    { enabled: !!list.data?.items.length && !list.data.inbox },
  );
  const profiles = useRpcQuery("agents.profiles", {});
  useTopicInvalidation("agents.changed", AGENT_KEYS);
  useForget();
  const forgotten = useDeleted();
  const [now, setNow] = useState(Date.now);
  const items = list.data?.items;
  const marks = list.data?.inbox ?? inbox.data?.items;
  const tasks = useMemo(() => {
    const rows = items ?? [];
    const visibleTasks = forgotten.size ? rows.filter((task) => !forgotten.has(task.id)) : rows;
    return withInbox(visibleTasks, marks ?? [], now);
  }, [items, marks, forgotten, now]);
  const summary = useMemo(() => {
    const groups = groupByUrgency(tasks, now);
    const waiting = groups.find((group) => group.key === "attention")?.items.length ?? 0;
    const results = groups.find((group) => group.key === "result")?.items.length ?? 0;
    const failures = groups.find((group) => group.key === "failed")?.items ?? [];
    return { groups, waiting, failed: failures.length > 0, attention: waiting + results + attentionCount(failures) };
  }, [tasks, now]);
  // Include closed tasks that have already aged out of the visible groups.
  const ended = useMemo(
    () => JSON.stringify(tasks.filter((task) => task.state === "closed").map((task) => task.id)),
    [tasks],
  );
  useEffect(() => {
    for (const id of JSON.parse(ended) as string[]) forgetEnded(id);
  }, [ended]);
  const profileItems = profiles.data?.items;
  const { deadline: visibleDeadline, missing } = useMemo(() => {
    const available = profileItems ?? [];
    return { deadline: nextDeadlineMs(tasks, available, now), missing: hookMissing(tasks, available, now) };
  }, [tasks, profileItems, now]);
  const visible = usePageVisible(visibleDeadline !== null);
  // The earliest snooze still changes the tray badge. Other row deadlines can
  // wait until this window is visible again.
  const snoozed = summary.groups.find((group) => group.key === "snoozed")?.items[0]?.inbox?.untilMs ?? null;
  useEffect(() => {
    // A suspended host can miss the timeout even if both deadlines were equal.
    const deadline = visible ? visibleDeadline : snoozed;
    if (deadline === null) return;
    const current = Date.now();
    if (current >= deadline) {
      setNow(current);
      return;
    }
    let timer: ReturnType<typeof setTimeout>;
    const wait = () => {
      const remaining = deadline - Date.now();
      if (remaining <= 0) {
        setNow(Date.now());
        return;
      }
      timer = setTimeout(wait, Math.min(Math.max(50, remaining), 2_147_483_647));
    };
    wait();
    return () => clearTimeout(timer);
  }, [visible, visibleDeadline, snoozed]);
  return {
    list,
    inbox,
    profiles,
    tasks,
    now,
    ...summary,
    hookMissing: missing,
  };
}
/** Shell owns this once; badges, status and navigation share its live list and subscription. */
export function AgentDataProvider({ children, startOnReady = false }: { children: ReactNode; startOnReady?: boolean }) {
  const client = useRpc();
  useEffect(() => watchChatActivation(client), [client]);
  const data = useSharedAgents(startOnReady);
  return <Context.Provider value={data}>{children}</Context.Provider>;
}
export function useAgentSummary() {
  return useContext(Context);
}
export function useAgentData() {
  const data = useAgentSummary();
  if (!data) throw new Error("AgentDataProvider missing");
  return data;
}
