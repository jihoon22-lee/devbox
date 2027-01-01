import type {
  BundleHeader,
  CompletionCriterion,
  Run,
  VerificationEvidence,
  WorkflowRunHeader,
} from "../../../rpc/gen/rpc";
import { checkLabel, failedRun } from "../../runs/runPresentation";
import { forNewTask } from "../criteria/model";
import { type AgentTask, ownerProject } from "../model";

export type Mode = "record" | "recipe";
export const RUN_LIMIT = 20;
export const MEMO_LIMIT = 4000;
export const MAX_SOURCES = 20;

export interface Choices {
  name: string;
  instruction: "prompt" | "user" | "followUp" | "none";
  includeTerminalQuotes: boolean;
  answer: boolean;
  run?: Run;
  evidence: boolean;
  failures: boolean;
  memo: string;
  profile: boolean;
  criteria: boolean;
  bundle?: BundleHeader;
  workflow?: WorkflowRunHeader;
}

export function project(task: AgentTask) {
  return ownerProject(task) ?? null;
}

export function scopedRuns(task: AgentTask, runs: Run[]) {
  return runs.filter((run) => run.agentId === task.id && run.projectId === project(task)).slice(0, RUN_LIMIT);
}

export function proofLines(proof: VerificationEvidence, runs: Run[], evidence: boolean, failures: boolean) {
  const text: string[] = [];
  if (evidence) {
    text.push(`검증 근거 · ${checkLabel(proof.run, proof.validity)}`);
    if (proof.before?.head) text.push(`검사 시작 HEAD · ${proof.before.head}`);
    if (proof.run.attemptId) text.push(`실행 시도 · ${proof.run.attemptId}`);
  }
  if (failures) {
    // The daemon can report other users of this working directory. Only a run
    // proven to be this task's may be named here.
    const failed = proof.unresolved.filter(({ runId, definition }) =>
      runs.some((run) => run.id === runId && run.defId === definition && failedRun(run)),
    );
    text.push(`이 작업의 미해결 실패 · 최근 실행 ${RUN_LIMIT}건에서 확인한 ${failed.length}건`);
    for (const failure of failed) text.push(`- ${failure.definition} · ${failure.runId}`);
    if (proof.historyLimited) text.push("앞선 실패가 더 있을 수 있습니다.");
  }
  return text;
}

/** A new task cannot inherit the receipt of a task that was delegated previously. */
export function recipeCriteria(items: CompletionCriterion[], run?: Run): CompletionCriterion[] {
  const criteria = forNewTask(items);
  if (!criteria) throw new RecordProblem("완료 조건을 다시 확인하세요.");
  for (const item of criteria) {
    if (item.source.kind === "result") item.source = { kind: "manual", checked: false };
  }
  if (run && !criteria.some(({ source }) => source.kind === "check" && source.definition === run.defId)) {
    criteria.push({ label: `${run.defId} 검사`, source: { kind: "check", definition: run.defId } });
  }
  return criteria;
}

export class RecordProblem extends Error {}
