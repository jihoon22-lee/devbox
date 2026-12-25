import type { QueryKey } from "@tanstack/react-query";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { forgetEnded } from "./chat/forgetEnded";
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
  ["agents.git_stats", {}],
  ["agents.get"],
  ["agents.changes"],
  ["agents.rebase_status"],
  ["agents.commits"],
  ["agents.patch"],
  ["agents.usage"],
  ["agents.discard_check"],
  ["agents.past"],
];
/** Of what is asked of a task, what a deleted record changes. */
const DELETED_KEYS: QueryKey[] = [
  ["agents.list", { includeClosedHours: 24 }],
  ["agents.get"],
  ["agents.deleted"],
  ["agents.past"],
];

/** Query keys scoped to a single agent task mutation, avoiding cross-task cache wipes. */
export function agentTaskKeys(id: string): QueryKey[] {
  return [
    ["agents.list", { includeClosedHours: 24 }],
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
function useSharedAgents() {
  const list = useRpcQuery("agents.list", { includeClosedHours: 24 });
  const profiles = useRpcQuery("agents.profiles", {});
  useTopicInvalidation("agents.changed", AGENT_KEYS);
  useTopicInvalidation("agents.history_deleted", DELETED_KEYS);
  const tasks = list.data?.items ?? [];
  const profileItems = profiles.data?.items ?? [];
  const ended = JSON.stringify(tasks.filter((task) => task.state === "closed").map((task) => task.id));
  useEffect(() => {
    for (const id of JSON.parse(ended) as string[]) forgetEnded(id);
  }, [ended]);
  const [now, setNow] = useState(Date.now);
  const deadline = nextDeadlineMs(tasks, profileItems, now);
  const visible = usePageVisible(deadline !== null);
  useEffect(() => {
    if (!visible || deadline === null) return;
    const current = Date.now();
    if (current >= deadline) {
      setNow(current);
      return;
    }
    const wait = Math.min(deadline - current, 2_147_483_647);
    const timer = setTimeout(() => setNow(Date.now()), Math.max(50, wait));
    return () => clearTimeout(timer);
  }, [visible, deadline]);
  return {
    list,
    profiles,
    tasks,
    now,
    groups: groupByUrgency(tasks, now),
    attention: attentionCount(tasks),
    waiting: tasks.filter((t) => t.state === "waiting").length,
    failed: tasks.some((t) => t.state === "failed"),
    hookMissing: hookMissing(tasks, profileItems, now),
  };
}
/** Shell owns this once; badges, status and navigation share its live list and subscription. */
export function AgentDataProvider({ children }: { children: ReactNode }) {
  const data = useSharedAgents();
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
