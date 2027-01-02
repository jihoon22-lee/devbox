import type { RpcClient } from "../../../rpc/client";
import type {
  AgentUsage,
  ChangeOverlap,
  ComparedFile,
  CompareReason,
  CriteriaView,
  Run,
  TaskComparison,
  VerificationEvidence,
} from "../../../rpc/gen/rpc";
import { checkLabel, failedRun } from "../../runs/runPresentation";
import { shown } from "../chat/unseen";
import { type AgentTask, isChat } from "../model";
import { project, RUN_LIMIT, scopedRuns } from "../records/model";
import type { TraceIdentity } from "./trace";

export const unavailable: Record<CompareReason, string> = {
  unavailable: "작업 폴더를 확인할 수 없습니다.",
  changed: "비교 중 변경됐습니다. 다시 읽으세요.",
  tooLarge: "확인할 수 있는 변경 한도를 넘었습니다.",
  unsupported: "이 작업은 파일 비교를 지원하지 않습니다.",
  binary: "텍스트로 읽을 수 없습니다.",
  missingBase: "기준 커밋을 찾을 수 없습니다.",
};
type Subject = Pick<
  AgentTask,
  "id" | "title" | "profile" | "projectId" | "state" | "createdMs" | "closedMs" | "updatedMs" | "mode"
>;
type Check = { runId: string; definition: string; scope?: string; label: string };
interface Checks {
  entries: Check[];
  failures: { runId: string; definition: string }[];
  limited: boolean;
}
export interface ResultRow {
  task: Subject;
  edits: TaskComparison;
  identity: TraceIdentity;
  usage?: AgentUsage;
  summary?: { label: string; position: number; atMs: number | null };
  criteria?: CriteriaView;
  checks?: Checks;
}
export interface Report {
  rows: ResultRow[];
  overlaps: ChangeOverlap[];
  atMs: number;
}
const attempt = async <T>(query: Promise<T>, signal: AbortSignal) => {
  try {
    return await query;
  } catch {
    signal.throwIfAborted();
    return undefined;
  }
};

export function totals(item: TaskComparison) {
  const sum = (get: (f: ComparedFile) => number | null) => item.files.reduce((n, f) => n + (get(f) ?? 0), 0);
  return {
    files: item.files.length,
    additions: sum((f) => f.additions),
    deletions: sum((f) => f.deletions),
    partial: !!item.reason || item.files.some((f) => !!f.reason || f.additions === null || f.deletions === null),
  };
}
const unknown = "알 수 없음";
export function usageText(usage?: AgentUsage) {
  const t = usage?.tokens;
  if (!t) return { tokens: unknown, cost: unknown };
  const n = (value: number) => value.toLocaleString("ko");
  const tokens = `입력 ${n(t.input)} · 출력 ${n(t.output)} · 캐시 읽기 ${n(t.cacheRead)} · 쓰기 ${n(t.cacheWrite)}${usage?.truncated ? " (일부)" : ""}`;
  const reported = t.reportedCostNanoUsd;
  const cost =
    !usage?.truncated && reported != null && Number.isSafeInteger(reported) && reported >= 0
      ? "USD " + (reported / 1e9).toLocaleString("en-US", { maximumFractionDigits: 9 })
      : unknown;
  return { tokens, cost };
}

function scope(checks?: Checks) {
  if (!checks || !checks.entries.length || checks.entries.some((entry) => !entry.scope)) return;
  return JSON.stringify(checks.entries.map((entry) => JSON.stringify([entry.definition, entry.scope])).sort());
}

export function comparisonWarnings(rows: ResultRow[]) {
  const warnings = new Set<string>();
  if (rows.some((row) => row.checks?.limited)) warnings.add("일부 검사 기록만 확인했습니다.");
  if (rows.length > 1) {
    const values = rows.map((row) => row.edits.baseOid);
    if (values.some((v) => !v)) warnings.add("일부 기준 커밋을 확인할 수 없습니다.");
    if (new Set(values.filter(Boolean)).size > 1) warnings.add("기준 커밋이 다릅니다.");
    const scopes = rows.map((row) => scope(row.checks));
    if (scopes.some((s) => !s)) warnings.add("검사 범위를 확인할 수 없습니다.");
    if (new Set(scopes.filter(Boolean)).size > 1) warnings.add("검사 범위가 다릅니다.");
    if (new Set(rows.flatMap((row) => row.edits.repository ?? [])).size > 1)
      warnings.add("저장소가 다릅니다. 변경 구간은 같은 저장소끼리만 비교합니다.");
  }
  return [...warnings];
}

const proofMatches = (row: Run, current?: VerificationEvidence) =>
  !!current &&
  current.run.id === row.id &&
  current.run.agentId === row.agentId &&
  current.run.projectId === row.projectId &&
  current.run.defId === row.defId &&
  current.run.attemptId === row.attemptId;

async function checks(client: RpcClient, task: AgentTask, edits: TaskComparison, signal: AbortSignal): Promise<Checks> {
  const page = await client.call(
    "runtime.runs",
    { agentId: task.id, projectId: project(task), limit: RUN_LIMIT, cursor: { at: "newest" } },
    { signal },
  );
  const selected = scopedRuns(task, page.items).filter((run) => run.kind === "task" || run.kind === "agentTest");
  const defs = new Set<string>();
  const latest = selected.filter((run) => {
    if (defs.has(run.defId)) return false;
    defs.add(run.defId);
    return true;
  });
  const failures = new Map<string, string>();
  const entries: Check[] = [];
  let limited = !!page.nextCursor || page.items.length >= RUN_LIMIT;
  for (const [i, run] of latest.entries()) {
    // Bound detailed Git snapshots. Anything else stays unverified.
    const proof =
      i < 3 ? await attempt(client.call("runtime.evidence", { runId: run.id }, { signal }), signal) : undefined;
    const fresh = proofMatches(run, proof) ? proof : undefined;
    const checked = fresh?.run ?? run;
    if (!fresh || fresh.historyLimited) limited = true;
    if (failedRun(checked)) failures.set(run.id, run.defId);
    for (const failure of fresh?.unresolved ?? []) {
      if (selected.some((other) => other.id === failure.runId && other.defId === failure.definition))
        failures.set(failure.runId, failure.definition);
      else limited = true;
    }
    const bound =
      !edits.reason &&
      !edits.archived &&
      edits.expect &&
      edits.headOid &&
      edits.worktree &&
      fresh?.current?.head === edits.headOid &&
      fresh.current.checkout === edits.worktree;
    const validity = !bound && fresh?.validity === "current" ? "unknown" : (fresh?.validity ?? "unknown");
    const label = checkLabel(checked, validity);
    entries.push({
      runId: run.id,
      definition: run.defId,
      scope: fresh?.before?.definition,
      label: edits.archived && !failedRun(checked) ? "보관한 변경 기준으로 확인 불가" : label,
    });
  }
  return { entries, limited, failures: [...failures].map(([runId, definition]) => ({ runId, definition })) };
}

async function describe(client: RpcClient, edits: TaskComparison, signal: AbortSignal): Promise<ResultRow> {
  const id = edits.id;
  const task = await client.call("agents.get", { id }, { signal });
  if (task.id !== id) throw new Error("다른 작업이 응답했습니다.");
  const chat = isChat(task) || task.wasChat;
  const [outline, conversation, usage, criteria, results] = await Promise.all([
    chat ? attempt(client.call("agents.outline", { id, before: null }, { signal }), signal) : undefined,
    isChat(task) ? attempt(client.call("agents.conversation", { id }, { signal }), signal) : undefined,
    attempt(client.call("agents.usage", { id }, { signal }), signal),
    attempt(client.call("agents.criteria", { id }, { signal }), signal),
    attempt(checks(client, task, edits, signal), signal),
  ]);
  const row = outline?.rows.find((row) => row.kind === "answer");
  const display = row?.label.trim()
    ? await attempt(client.call("secrets.mask", { text: row.label }, { signal }), signal)
    : undefined;
  const current =
    conversation?.id === id && conversation.generation === task.chat?.generation ? conversation : undefined;
  signal.throwIfAborted();
  const { title, profile, projectId, state, createdMs, closedMs, updatedMs, mode } = task;
  return {
    task: { id, title, profile, projectId, state, createdMs, closedMs, updatedMs, mode },
    edits,
    identity: {
      id,
      projectId,
      tool: current?.tool ?? profile,
      model: current?.reported.model,
      generation: current?.generation ?? task.chat?.generation,
    },
    summary: row && display ? { label: shown(display.text), position: row.position, atMs: row.atMs } : undefined,
    usage: usage ?? (task.tokens ? { tokens: task.tokens, truncated: true } : undefined),
    criteria: criteria?.id === id ? criteria : undefined,
    checks: results,
  };
}

/** The user chooses a bounded set. Git and verification reads never run in the task list. */
export async function loadComparison(client: RpcClient, ids: string[], signal: AbortSignal): Promise<Report> {
  if (ids.length < 1 || ids.length > 4 || ids.some((id) => !id.trim()) || new Set(ids).size !== ids.length)
    throw new Error("작업을 한 개에서 네 개까지 선택하세요.");
  const summary = await client.call("agents.compare", { ids }, { signal });
  const byId = new Map(summary.items.map((row) => [row.id, row]));
  if (
    summary.items.length !== ids.length ||
    ids.some((id) => !byId.has(id)) ||
    summary.overlaps.some((pair) => !byId.has(pair.left) || !byId.has(pair.right) || pair.left === pair.right)
  )
    throw new Error("선택한 작업이 바뀌었습니다.");
  const rows: ResultRow[] = [];
  for (const id of ids) {
    signal.throwIfAborted();
    rows.push(await describe(client, byId.get(id)!, signal));
  }
  // On an explicit comparison only, fence slowly collected evidence with a second
  // snapshot. A successful check must not label a different view of the same HEAD.
  if (
    rows.some(
      ({ edits, checks, criteria }) =>
        edits.expect &&
        !edits.archived &&
        (checks?.entries.length || criteria?.items.some((c) => c.source.kind === "check")),
    )
  ) {
    const verified = await client.call("agents.compare", { ids }, { signal });
    if (
      verified.items.length !== rows.length ||
      rows.some(({ edits }) => {
        const current = verified.items.find((r) => r.id === edits.id);
        return (
          !current ||
          current.expect !== edits.expect ||
          current.archived !== edits.archived ||
          current.headOid !== edits.headOid ||
          current.worktree !== edits.worktree ||
          current.reason !== edits.reason
        );
      })
    )
      throw new Error("검사 근거를 읽는 동안 변경됐습니다. 다시 비교하세요.");
  }
  return { rows, overlaps: summary.overlaps, atMs: Date.now() };
}
