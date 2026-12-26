import type { RpcClient } from "../../../rpc/client";
import type { ChangeStatus, ChatTimeline, Run, TurnChanges } from "../../../rpc/gen/rpc";
import { liveRun } from "../../runs/runPresentation";
import { changeText, noticeText } from "../chat/chatText";
import type { AgentTask } from "../model";

export interface HandoverFacts {
  goal: string;
  answers: { position: number; text: string }[];
  files: { path: string; change: string }[] | null;
  filesFrom: "git" | "tool";
  checks: { name: string; result: "passed" | "failed" | "stopped" | "running"; atMs: number }[] | null;
  left: string;
  timelineFailed?: boolean;
  earlierTurns?: boolean;
  omittedFiles?: number;
}

async function history(client: RpcClient, task: AgentTask) {
  const answers: HandoverFacts["answers"] = [];
  let goal = task.prompt;
  let before: number | undefined;
  let left = "";
  let latest = true;
  for (let page = 0; page < 10; page++) {
    let rows: ChatTimeline;
    try {
      rows = await client.call("agents.timeline", { id: task.id, before });
    } catch {
      return { goal, answers, left, timelineFailed: true };
    }
    for (const { position, body } of rows.items.toReversed()) {
      if (body.kind === "user" && !task.prompt.trim()) goal = body.text;
      if (body.kind === "answer" && answers.length < 30) answers.push({ position, text: body.text });
      if (!latest) continue;
      if (body.kind === "user" || body.kind === "answer") latest = false;
      if (body.kind === "notice" && ["turnStopped", "turnFailed", "toolEnded"].includes(body.code)) {
        left = noticeText(body).split(/[\r\n]/, 1)[0]!;
        latest = false;
      }
    }
    if (!rows.more || !rows.items.length) break;
    before = rows.items[0]!.position;
  }
  return { goal, answers, left };
}

const status: Record<ChangeStatus, string> = {
  added: "추가",
  modified: "수정",
  deleted: "삭제",
  renamed: "이름 변경",
  unmerged: "충돌",
};

async function filesOf(client: RpcClient, task: AgentTask) {
  const id = task.id;
  if (task.baseBranch) {
    const changes = await client.call("agents.handover_changes", { id });
    return { files: changes?.map(({ path, status: kind }) => ({ path, change: status[kind] })) ?? null };
  }
  const latest = new Map<string, string>();
  let omittedFiles = 0;
  let turn: string | undefined;
  for (let n = 0; n < 30; n++) {
    const page: TurnChanges = await client.call("agents.turn_changes", { id, turn });
    for (const { path, steps } of page.files) {
      const last = steps.at(-1);
      if (!latest.has(path)) latest.set(path, last ? changeText(last.change) : "");
    }
    omittedFiles += page.more;
    turn = page.previous ?? undefined;
    if (!turn) break;
  }
  return { files: Array.from(latest, ([path, change]) => ({ path, change })), earlierTurns: !!turn, omittedFiles };
}

function resultOf(run: Run) {
  if (liveRun(run)) return "running";
  if (run.state === "stopped") return "stopped";
  return run.state === "exited" && run.exit?.code === 0 ? "passed" : "failed";
}

async function checksOf(client: RpcClient, agentId: string) {
  const { items } = await client.call("runtime.runs", { projectId: null, agentId, limit: 256 });
  const seen = new Set<string>();
  const checks: NonNullable<HandoverFacts["checks"]> = [];
  // runtime.runs returns the newest first.
  for (const run of items) {
    if (seen.has(run.defId)) continue;
    seen.add(run.defId);
    checks.push({ name: run.defId, result: resultOf(run), atMs: run.endedMs ?? run.startedMs });
    if (checks.length === 20) break;
  }
  return checks;
}

export async function collect(client: RpcClient, task: AgentTask): Promise<HandoverFacts> {
  const [rows, changes, checks] = await Promise.all([
    history(client, task),
    filesOf(client, task).catch(() => ({ files: null })),
    checksOf(client, task.id).catch(() => null),
  ]);
  return { ...rows, ...changes, filesFrom: task.baseBranch ? "git" : "tool", checks };
}
