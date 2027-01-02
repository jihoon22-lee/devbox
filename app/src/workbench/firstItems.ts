import { bucket } from "../features/agents/inbox";
import type { AgentTask } from "../features/agents/model";
import type { Session } from "../features/terminal/useSessions";
import type { TargetOf } from "./target";

/** Name rows from the same snapshot that selected them, without another terminal list observer. */
export type FirstItem =
  | { target: TargetOf<"agent">; atMs: number; task: AgentTask; session?: never }
  | { target: TargetOf<"terminal">; atMs: number; session: Session; task?: never };

const RECENT = 8;
const taskItem = (task: AgentTask, atMs: number): FirstItem => ({ target: { kind: "agent", id: task.id }, atMs, task });

/**
 * `waiting`: the tasks that wait for input, the longest waiting first.
 * `recent`: the other open tasks and the live shells, the newest first. A task's own shell is not one.
 */
export function firstItems(
  tasks: AgentTask[],
  sessions: Session[],
): { waiting: FirstItem[]; results: FirstItem[]; failed: FirstItem[]; snoozed: FirstItem[]; recent: FirstItem[] } {
  const waiting = tasks
    .filter((task) => bucket(task) === "attention")
    .map((task) => taskItem(task, task.inbox?.atMs ?? task.attention?.atMs ?? task.updatedMs))
    .sort((a, b) => a.atMs - b.atMs);
  const results = tasks
    .filter((task) => bucket(task) === "result")
    .map((task) => taskItem(task, task.inbox?.atMs ?? task.updatedMs))
    .sort((a, b) => b.atMs - a.atMs);
  const failed = tasks
    .filter((task) => bucket(task) === "failed")
    .map((task) => taskItem(task, task.inbox?.atMs ?? task.updatedMs))
    .sort((a, b) => b.atMs - a.atMs);
  const snoozed = tasks
    .filter((task) => bucket(task) === "snoozed")
    .map((task) => taskItem(task, task.inbox!.untilMs!))
    .sort((a, b) => a.atMs - b.atMs);
  const others = tasks
    .filter((task) => !["attention", "snoozed", "result", "failed", "closed"].includes(bucket(task)))
    .map((task) => taskItem(task, task.updatedMs));
  const shells = sessions
    .filter((session) => session.alive && session.kind !== "agent")
    .map((session): FirstItem => ({ target: { kind: "terminal", id: session.id }, atMs: session.createdMs, session }));
  return {
    waiting,
    results,
    failed,
    snoozed,
    recent: [...others, ...shells].sort((a, b) => b.atMs - a.atMs).slice(0, RECENT),
  };
}
