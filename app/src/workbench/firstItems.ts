import type { AgentTask } from "../features/agents/model";
import type { Session } from "../features/terminal/useSessions";
import type { TargetOf } from "./target";

export interface FirstItem {
  target: TargetOf<"agent"> | TargetOf<"terminal">;
  atMs: number;
}

const RECENT = 8;
const taskItem = (task: AgentTask, atMs: number): FirstItem => ({ target: { kind: "agent", id: task.id }, atMs });

/**
 * `waiting`: the tasks that wait for input, the longest waiting first.
 * `recent`: the other open tasks and the live shells, the newest first. A task's own shell is not one.
 */
export function firstItems(tasks: AgentTask[], sessions: Session[]): { waiting: FirstItem[]; recent: FirstItem[] } {
  const waiting = tasks
    .filter((task) => task.state === "waiting")
    .map((task) => taskItem(task, task.attention?.atMs ?? task.updatedMs))
    .sort((a, b) => a.atMs - b.atMs);
  const others = tasks
    .filter((task) => task.state !== "waiting" && task.state !== "closed")
    .map((task) => taskItem(task, task.updatedMs));
  const shells = sessions
    .filter((session) => session.alive && session.kind !== "agent")
    .map((session): FirstItem => ({ target: { kind: "terminal", id: session.id }, atMs: session.createdMs }));
  return { waiting, recent: [...others, ...shells].sort((a, b) => b.atMs - a.atMs).slice(0, RECENT) };
}
