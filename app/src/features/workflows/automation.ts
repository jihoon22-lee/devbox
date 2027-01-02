import { hashKey } from "@tanstack/react-query";
import type {
  AgentTask,
  AutomationGrant,
  AutomationPhase,
  AutomationPreview,
  AutomationReason,
  AutomationRequest,
  AutomationTrigger,
  WorkflowRun,
  WorkflowStep,
} from "../../rpc/gen/rpc";
import { ownerProject } from "../agents/model";
import { opaque, prerequisites, validInstruction } from "./graph";
import { completeRun } from "./model";

export const phaseLabels: Record<AutomationPhase, string> = {
  armed: "허용 중",
  held: "보류됨",
  consumed: "허용 사용 완료",
  expired: "기간 만료",
  revoked: "철회됨",
  unconfirmed: "처리 여부 확인 필요",
};
export const reasons: Record<AutomationReason, string> = {
  targetChanged: "대상이나 검토한 내용이 바뀌었습니다.",
  notReady: "대화, 도구 또는 실행이 준비되지 않았습니다.",
  unknown: "조건의 결과를 확인할 수 없습니다.",
  paused: "사용자가 진행을 멈췄습니다.",
  stopped: "대화나 실행이 중단됐습니다.",
  restarted: "데몬이 다시 시작됐습니다.",
  missed: "정한 시각에 처리할 수 없었습니다.",
  expired: "허용 기간이 지났습니다.",
  duplicate: "이미 처리한 조건입니다.",
  limit: "허용한 호출 한도에 도달했습니다.",
  locked: "비밀 저장소가 잠겼습니다.",
  user: "사용자가 직접 처리했습니다.",
  condition: "실행 조건을 충족하지 못했습니다.",
  unconfirmed: "접수 여부나 결과를 확인하지 못했습니다.",
};

export const eligibleChat = (t: AgentTask, follow: boolean) =>
  !!ownerProject(t) &&
  t.mode === "chat" &&
  !t.imported &&
  !t.wasChat &&
  !t.delegatedBy &&
  (!follow ||
    (t.state === "idle" &&
      !t.toolExited &&
      t.closedMs === null &&
      t.chat?.process === "on" &&
      !t.chat.unknown &&
      !t.chat.waiting));

// A direct grant uses its own ID for a synthetic run. Keep the manual controls
// hidden even between reading that run and receiving the grants list.
export function syntheticRun(run: WorkflowRun) {
  const { definition } = run;
  const first = definition.steps[0];
  return (
    definition.id === run.id &&
    definition.version === 1 &&
    definition.steps.length === 1 &&
    first?.id === "follow" &&
    first.action.type === "followUp"
  );
}

export const isDirect = (run: WorkflowRun, grant?: AutomationGrant) =>
  syntheticRun(run) || (grant?.request.scope.type === "task" && grant.id === run.id);

export function selectableSteps(run: WorkflowRun) {
  if (run.state !== "active" || syntheticRun(run) || !completeRun(run)) return [];
  return run.definition.steps.filter((s, index) => {
    const row = run.steps[index];
    if (
      !row ||
      row.requestId ||
      (row.state !== "pending" && row.state !== "awaiting") ||
      !["agent", "followUp", "check"].includes(s.action.type)
    )
      return false;
    const { path, issue } = prerequisites(run.definition.steps, s);
    return (
      !issue &&
      !run.steps.some(
        (p) =>
          path.has(p.step) &&
          (path.get(p.step) === "unknown" || ["unknown", "unconfirmed", "skipped"].includes(p.state)),
      )
    );
  });
}

export const transfers = (step: WorkflowStep) =>
  (step.action.type === "agent" || step.action.type === "followUp") && !!step.action.share.length;

export type AutomationDraft = {
  task: string;
  instruction: string;
  trigger: AutomationTrigger;
  steps: string[];
  maxCalls: number;
  minutes: number;
  notBefore: string;
  allowTransfer: boolean;
};

export function blankAutomation(task = ""): AutomationDraft {
  return {
    task,
    instruction: "",
    trigger: { type: "atTime" },
    steps: [],
    maxCalls: 3,
    minutes: 1440,
    notBefore: "",
    allowTransfer: false,
  };
}

export function localInput(ms: number) {
  return new Date(ms - new Date(ms).getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

export function automationRequest(
  draft: AutomationDraft,
  run: WorkflowRun | undefined,
  now: number,
  id = "",
): { request?: AutomationRequest; error?: string } {
  const { minutes, notBefore, maxCalls, task, steps, instruction, trigger } = draft;
  if (!Number.isInteger(minutes) || minutes < 1 || minutes > 1440)
    return { error: "허용 기간을 1분에서 1,440분 사이로 정하세요." };
  // Leave a little room for the clocks on Windows and in WSL to disagree.
  const expiresMs = now + minutes * 60_000 - (minutes === 1440 ? 5000 : 0);
  const notBeforeMs = notBefore ? new Date(notBefore).getTime() : null;
  if (
    notBeforeMs !== null &&
    (!Number.isFinite(notBeforeMs) ||
      localInput(notBeforeMs) !== notBefore ||
      notBeforeMs <= now ||
      notBeforeMs >= expiresMs)
  )
    return { error: "시작 시각은 지금 이후, 허용 기간이 끝나기 전으로 정하세요." };
  const common = { id, expiresMs, notBeforeMs };
  if (run) {
    const chosen = selectableSteps(run).filter((s) => steps.includes(s.id));
    if (!steps.length || steps.length !== chosen.length) return { error: "허용할 작업이나 검사를 선택하세요." };
    if (!Number.isInteger(maxCalls) || maxCalls < 1 || maxCalls > 3)
      return { error: "모델 호출은 1~3회까지 허용할 수 있습니다." };
    const allowTransfer = chosen.some(transfers);
    if (allowTransfer && !draft.allowTransfer) return { error: "선택한 결과의 전달 범위를 확인하세요." };
    return {
      request: {
        ...common,
        maxCalls,
        allowTransfer,
        scope: { type: "workflow", run: run.id, change: run.change, steps: chosen.map((s) => s.id) },
      },
    };
  }
  if (!opaque(task)) return { error: "지시를 받을 대화를 선택하세요." };
  if (!validInstruction(instruction))
    return { error: "첫머리의 /, 탭과 보이지 않는 문자를 빼고 지시를 16 KiB까지 입력하세요." };
  if (trigger.type === "atTime" && !notBeforeMs) return { error: "지시를 보낼 시각을 정하세요." };
  if (trigger.type === "check" && !opaque(trigger.runId)) return { error: "진행 중인 검사 하나를 선택하세요." };
  if (trigger.type === "delegation" && (trigger.child === task || !opaque(trigger.child)))
    return { error: "이 대화에서 맡긴 작업을 선택하세요." };
  if (trigger.type === "prerequisite" && (trigger.task === task || !opaque(trigger.task)))
    return { error: "같은 프로젝트에서 진행 중인 다른 대화를 선택하세요." };
  return {
    request: { ...common, maxCalls: 1, allowTransfer: false, scope: { type: "task", task, instruction, trigger } },
  };
}

export function previewError(request: AutomationRequest, reply: AutomationPreview, run?: WorkflowRun): string | null {
  const bad = "미리 본 내용이 요청과 다릅니다. 대상을 다시 확인하세요.";
  const { scope, expiresMs, notBeforeMs } = request;
  const { observation, nowMs, run: shown } = reply;
  if (
    !reply.expect ||
    !completeRun(shown) ||
    shown.state !== "active" ||
    !Number.isSafeInteger(nowMs) ||
    expiresMs <= nowMs ||
    expiresMs - nowMs > 86_400_000 ||
    (notBeforeMs !== null && notBeforeMs <= nowMs) ||
    hashKey([request]) !== hashKey([reply.request])
  )
    return bad;
  if (scope.type === "workflow") return !run || hashKey([run]) !== hashKey([shown]) ? bad : null;
  const step = shown.definition.steps[0];
  if (
    !syntheticRun(shown) ||
    shown.id !== request.id ||
    shown.change !== 1 ||
    shown.steps[0]?.state !== "awaiting" ||
    shown.steps[0]?.requestId ||
    step?.needs.length ||
    step?.action.type !== "followUp" ||
    step.action.task !== scope.task ||
    step.action.instruction !== scope.instruction ||
    step.action.share.length
  )
    return bad;
  if (scope.trigger.type === "atTime" && observation.point !== notBeforeMs) return bad;
  if (
    scope.trigger.type === "usageReset" &&
    (!Number.isSafeInteger(observation.point) || observation.point <= nowMs || observation.point >= expiresMs)
  )
    return "사용량 초기화 시각을 확인할 수 없습니다. 허용 기간 안의 확정된 시각이 필요합니다.";
  return null;
}

export function triggerLabel(trigger: AutomationTrigger) {
  switch (trigger.type) {
    case "atTime":
      return "정해진 시각";
    case "check":
      return trigger.success ? "검사 성공" : "검사 실패";
    case "prerequisite":
      return "다른 대화의 지시 완료";
    case "delegation":
      return "맡긴 작업의 결과 도착";
    case "usageReset":
      return "사용량 초기화";
  }
}
