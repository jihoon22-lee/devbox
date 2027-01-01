import { hashKey } from "@tanstack/react-query";
import { RpcError } from "../../rpc/client";
import type {
  StepState,
  WorkflowBinding,
  WorkflowDefinition,
  WorkflowProgress,
  WorkflowRun,
  WorkflowState,
  WorkflowStep,
} from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { visibleTrustText } from "../projects/visibleTrustText";
import { conditions } from "./graph";

export const show = visibleTrustText;
export const time = (ms: number) => new Date(ms).toLocaleString("ko-KR");
export const stateLabels: Record<WorkflowState, string> = {
  active: "진행 중",
  paused: "멈춤",
  cancelled: "취소됨",
  failed: "실패",
  completed: "완료",
  unconfirmed: "처리 여부 확인 필요",
};
export const stepLabels: Record<StepState, string> = {
  pending: "앞 단계 대기",
  awaiting: "사용자 확인 대기",
  dispatching: "요청 중",
  running: "진행 중",
  success: "성공",
  failure: "실패",
  unknown: "결과 알 수 없음",
  skipped: "건너뜀",
  unconfirmed: "처리 여부 확인 필요",
};

export function problem(error: unknown) {
  if (!(error instanceof RpcError)) return "워크플로를 확인할 수 없습니다. 연결과 저장된 내용을 확인하세요.";
  switch (error.code) {
    case "workflows.changed":
      return "정의, 실행 상태 또는 대상이 달라졌습니다. 다시 확인하세요.";
    case "workflows.not_found":
      return "저장한 워크플로나 실행 기록을 찾을 수 없습니다.";
    case "workflows.invalid_input":
      return "단계의 입력, 앞 단계 조건과 결과 전달 범위를 확인하세요.";
    case "workflows.cycle":
      return "서로를 기다리는 단계가 있습니다. 앞 단계 조건을 바꾸세요.";
    case "workflows.busy":
      return "진행 중인 요청이 있습니다. 실행 기록에서 진행 상황을 확인하세요.";
    case "workflows.limit":
      return "워크플로, 단계 또는 입력 크기가 한도를 넘었습니다.";
    case "workflows.not_ready":
      return "프로젝트와 도구, 작업 상태, 검사 설정과 권한을 확인하고 다시 시도하세요.";
    case "workflows.sensitive":
      return "비밀 값을 확인할 수 없거나 입력에 비밀이 있습니다. 비밀 저장소를 열고 입력을 확인하세요.";
    case "workflows.unconfirmed":
    case "connection_lost":
    case "result_unknown":
      return "처리 여부를 확인하지 못했습니다. 다시 요청하기 전에 실행 기록을 확인하세요.";
    default:
      return messageText(error.code, error.detail, error.diagnosticId);
  }
}

export const sameDefinition = (a: WorkflowDefinition, b: WorkflowDefinition) => hashKey([a]) === hashKey([b]);

export function bound(definition: WorkflowDefinition, bindings: WorkflowBinding[]) {
  return (
    bindings.length === definition.steps.length &&
    definition.steps.every((s, i) => bindings[i]?.step === s.id && !!bindings[i]?.marker)
  );
}

export function completeRun(run: WorkflowRun) {
  return (
    bound(run.definition, run.bindings) &&
    run.steps.length === run.definition.steps.length &&
    run.definition.steps.every((s, i) => run.steps[i]?.step === s.id)
  );
}

export function stepName(steps: WorkflowStep[], id: string) {
  const index = steps.findIndex((s) => s.id === id);
  return index < 0 ? show(id) : index + 1 + ". " + show(steps[index]!.label || id);
}

export function dependencyText(steps: WorkflowStep[], step: WorkflowStep) {
  if (!step.needs.length) return "앞 단계 없음";
  return step.needs.map(({ step, on }) => stepName(steps, step) + " · " + conditions[on]).join(" / ");
}

export function resultText(progress: WorkflowProgress) {
  return [
    stepLabels[progress.state],
    progress.task && "작업 " + show(progress.task),
    progress.runId && "실행 " + show(progress.runId),
  ]
    .filter(Boolean)
    .join(" · ");
}

export const sharingNote =
  "선택한 단계의 이름과 상태, 작업·실행 ID만 전달합니다. 다른 프로젝트에도 전달될 수 있습니다. 파일과 대화 내용은 포함하지 않습니다.";
export const needsNote = "앞 단계의 조건을 모두 만족해야 합니다. 건너뛴 단계는 어떤 조건도 충족하지 않습니다.";
