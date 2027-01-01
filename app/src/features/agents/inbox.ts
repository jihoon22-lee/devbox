import type { AttentionItem, Topics } from "../../rpc/gen/rpc";
import type { AgentTask } from "./model";

export function deferUntil(choice: "30m" | "2h" | "tomorrow" | "custom", now: number, custom = "") {
  if (choice === "30m") return now + 30 * 60_000;
  if (choice === "2h") return now + 2 * 3600_000;
  const date = new Date(choice === "custom" ? custom : now);
  if (choice === "tomorrow") {
    date.setDate(date.getDate() + 1);
    date.setHours(9, 0, 0, 0);
  }
  return date.getTime() > now ? date.getTime() : undefined;
}

/** A new question can arrive before its inbox snapshot. Never hide it behind an older timer. */
export function withInbox(tasks: AgentTask[], items: AttentionItem[], now: number): AgentTask[] {
  if (items.length === 0) return tasks.slice();
  const byId = new Map<string, AttentionItem>();
  for (const item of items) byId.set(item.id, item);
  return tasks.map((task) => {
    const entry = byId.get(task.id);
    if (!entry || task.state === "closed") return task;
    const live = task.attention;
    if (live?.kind === "input" && entry.kind !== "request") return task;
    if (live?.kind === "failed" && entry.kind !== "failed") return task;
    if (task.state === "waiting" && entry.kind !== "request" && entry.kind !== "estimated") return task;
    if (task.state === "failed" && entry.kind !== "failed") return task;
    if (
      entry.kind !== "result" &&
      live &&
      ((entry.seq != null && live.seq !== entry.seq) ||
        live.atMs !== entry.atMs ||
        (live.request ?? null) !== entry.request)
    )
      return task;
    if (
      entry.kind === "request" &&
      task.state !== "waiting" &&
      live?.kind !== "input" &&
      !(task.state === "idle" && live?.kind === "idle" && entry.seq === live.seq)
    )
      return task;
    if (entry.kind === "estimated" && task.state !== "waiting") return task;
    const inbox = entry.untilMs !== null && entry.untilMs <= now ? { ...entry, untilMs: null } : entry;
    return { ...task, inbox };
  });
}

export function bucket(task: AgentTask) {
  if (task.state === "closed") return "closed";
  if (task.inbox?.untilMs) return "snoozed";
  if (task.inbox?.kind === "estimated" || task.attention?.kind === "output") return "estimated";
  if (task.inbox?.kind === "request" || task.state === "waiting" || task.attention?.kind === "input")
    return "attention";
  if (task.state === "failed" || task.inbox?.kind === "failed" || task.attention?.kind === "failed") return "failed";
  if (task.inbox?.kind === "result" && task.inbox.unread) return "result";
  return task.state;
}

export function displayedState(task: AgentTask): AgentTask["state"] {
  if (task.state === "idle") {
    if (task.attention?.kind === "input" || task.inbox?.kind === "request") return "waiting";
    if (task.attention?.kind === "failed" || task.inbox?.kind === "failed") return "failed";
  }
  return task.state;
}

export function inboxLabel(task: AgentTask) {
  if (task.attention?.kind === "estimatedIdle" && bucket(task) === "idle") return "화면에서 다음 지시 대기 추정";
  switch (bucket(task)) {
    case "snoozed":
      return `${new Date(task.inbox!.untilMs!).toLocaleString("ko-KR", { dateStyle: "short", timeStyle: "short" })}까지 미룸`;
    case "result":
      return "새 결과";
    case "estimated":
      return "화면에서 입력 대기 추정";
    case "attention":
      return task.inbox?.requester ? `요청한 곳 · ${task.inbox.requester}` : undefined;
    default:
      return undefined;
  }
}

export function deferredEvent(
  entry: AttentionItem | undefined,
  event: Pick<Topics["agents.attention"], "seq" | "atMs" | "state" | "kind" | "request">,
  now: number,
) {
  if (!entry?.untilMs || entry.untilMs <= now) return false;
  if (event.kind === "idle" || event.kind === "output" || (!event.kind && event.state === "idle")) return true;
  return (
    (entry.seq ?? null) === (event.seq ?? null) &&
    entry.atMs === event.atMs &&
    entry.request === (event.request ?? null)
  );
}
