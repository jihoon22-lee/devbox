import type { QueryKey } from "@tanstack/react-query";
import { createContext, type ReactNode, useContext, useEffect, useMemo, useState } from "react";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { usePageVisible } from "../../shell/visibility";
import { watchChatActivation } from "./chat/chatActivation";
import { forgetEnded } from "./chat/forgetEnded";
import { useDeleted } from "./history/deleted";
import { useForget } from "./history/useForget";
import { bucket, withInbox } from "./inbox";
import {
  type AgentTask,
  attentionCount,
  groupByUrgency,
  hookless,
  hookMissing,
  isChat,
  type ToolProfile,
} from "./model";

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
  const tasks = useMemo(() => {
    const rows = list.data?.items ?? [];
    const visibleTasks = forgotten.size ? rows.filter((task) => !forgotten.has(task.id)) : rows;
    return withInbox(visibleTasks, list.data?.inbox ?? inbox.data?.items ?? [], now);
  }, [list.data, inbox.data, forgotten, now]);
  const profileItems = profiles.data?.items ?? [];
  const ended = JSON.stringify(tasks.filter((task) => task.state === "closed").map((task) => task.id));
  useEffect(() => {
    for (const id of JSON.parse(ended) as string[]) forgetEnded(id);
  }, [ended]);
  const deadline = nextDeadlineMs(tasks, profileItems, now);
  const visible = usePageVisible(deadline !== null);
  // Deferred requests still change the badge while the main window lives in the tray.
  const deferred = tasks.some((task) => !!task.inbox?.untilMs);
  useEffect(() => {
    if ((!visible && !deferred) || deadline === null) return;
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
  }, [visible, deadline, deferred]);
  return {
    list,
    inbox,
    profiles,
    tasks,
    now,
    groups: groupByUrgency(tasks, now),
    attention: attentionCount(tasks),
    waiting: tasks.filter((t) => bucket(t) === "attention").length,
    failed: tasks.some((t) => bucket(t) === "failed"),
    hookMissing: hookMissing(tasks, profileItems, now),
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
