import type {
  WorkflowBinding,
  WorkflowDefinition,
  WorkflowPreview,
  WorkflowRun,
  WorkflowStep,
} from "../../rpc/gen/rpc";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { referenceBlock } from "../agents/context/model";
import { visibleTrustNote } from "../projects/visibleTrustText";
import { kinds } from "./graph";
import { dependencyText, needsNote, sharingNote, show, stepName } from "./model";
import s from "./Workflow.module.css";

function Binding({ binding, step }: { binding: WorkflowBinding; step: WorkflowStep }) {
  const a = step.action;
  const root = (a.type === "check" && a.agentStep) || (a.type === "agent" && a.baseBranch !== null);
  const target = a.type === "agent" || a.type === "followUp";
  return (
    <>
      <dl>
        {binding.projectId && (
          <>
            <dt>프로젝트</dt>
            <dd>{show(binding.projectId)}</dd>
          </>
        )}
        {binding.path && (
          <>
            <dt>{root ? "프로젝트 폴더" : "작업 폴더"}</dt>
            <dd>{show(binding.path)}</dd>
          </>
        )}
        {binding.branch && (
          <>
            <dt>{root ? "기준 브랜치" : "브랜치"}</dt>
            <dd>{show(binding.branch)}</dd>
          </>
        )}
        {binding.profile && (
          <>
            <dt>도구 프로필</dt>
            <dd>{show(binding.profile)}</dd>
          </>
        )}
        {target && (
          <>
            <dt>모델</dt>
            <dd>{show(binding.model ?? "도구 기본값")}</dd>
            <dt>권한</dt>
            <dd>{show(binding.permission ?? "도구 프로필과 폴더 설정에 따름")}</dd>
          </>
        )}
      </dl>
      {binding.detail && (a.type !== "confirm" || a.question !== binding.detail) && (
        <p className={s.text}>{show(binding.detail)}</p>
      )}
    </>
  );
}

function ActionText({ step, steps, run }: { step: WorkflowStep; steps: WorkflowStep[]; run?: WorkflowRun }) {
  const a = step.action;
  switch (a.type) {
    case "branch":
      return <p>{stepName(steps, a.source)} 단계의 결과를 그대로 전합니다.</p>;
    case "parallel":
      return <p>기다리는 다음 단계들을 함께 준비합니다.</p>;
    case "wait":
      return (
        <p>
          {a.target.type === "task" ? "에이전트 작업" : "실행"} · {show(a.target.id)}의 결과만 확인합니다.
        </p>
      );
    case "confirm":
      return <pre>{show(a.question)}</pre>;
    case "agent":
      return (
        <p>
          새 대화 · {a.baseBranch === null ? "등록된 프로젝트 폴더" : "별도 작업 폴더 · 기준 " + show(a.baseBranch)}
        </p>
      );
    case "followUp":
      return <p>이어서 지시할 작업 · {show(a.task)}</p>;
    case "record":
      return <p>노트 초안만 만듭니다. 노트를 바꾸지 않습니다.</p>;
    case "check": {
      const task = run?.steps.find((row) => row.step === a.agentStep)?.task;
      return (
        <p>
          {a.agentStep ? stepName(steps, a.agentStep) + " 단계의 작업 폴더" : "등록된 프로젝트 작업"}
          {task && " · 작업 " + show(task)} · {show(a.definition)}
        </p>
      );
    }
  }
}

// Keep this a display of the daemon's fixed projection, never a prompt submitted by the UI.
export function reviewedInstruction(step: WorkflowStep, run?: WorkflowRun) {
  const a = step.action;
  if (!("instruction" in a)) return null;
  if (!a.share.length || !run) return a.instruction;
  const lines: string[] = [];
  for (const key of a.share) {
    const source = run.definition.steps.find((s) => s.id === key);
    const p = run.steps.find((row) => row.step === key);
    if (!source || !p || (p.state !== "success" && p.state !== "failure" && p.state !== "unknown")) return null;
    const status = { success: "성공", failure: "실패", unknown: "확인 불가" }[p.state];
    const ids = [p.task && " · 작업 ID " + p.task, p.runId && " · 실행 ID " + p.runId].filter(Boolean).join("");
    lines.push("- " + source.label + " · " + status + ids);
  }
  return a.instruction + "\n\n" + referenceBlock(["선택한 선행 결과\n" + lines.join("\n")]);
}

export function StepSummary({
  definition,
  step,
  binding,
  run,
}: {
  definition: WorkflowDefinition;
  step: WorkflowStep;
  binding?: WorkflowBinding;
  run?: WorkflowRun;
}) {
  const a = step.action;
  const text = reviewedInstruction(step, run);
  return (
    <div className={s.group}>
      <small>{dependencyText(definition.steps, step)}</small>
      {!binding && "projectId" in a && <p>프로젝트 · {show(a.projectId)}</p>}
      {!binding && a.type === "agent" && <p>도구 프로필 · {show(a.profile)}</p>}
      <ActionText step={step} steps={definition.steps} run={run} />
      {binding && <Binding binding={binding} step={step} />}
      {"share" in a && a.share.length > 0 && (
        <p>
          {a.type === "record" ? "기록할 결과" : "함께 전달할 결과"} ·{" "}
          {a.share.map((id) => stepName(definition.steps, id)).join(", ")}
        </p>
      )}
      {"instruction" in a && (
        <>
          <strong>{run && text ? "보낼 지시" : "고정 지시"}</strong>
          <pre>{show(text ?? a.instruction)}</pre>
        </>
      )}
    </div>
  );
}

export type ReviewRequest = { kind: "save" } | { kind: "preview"; preview: WorkflowPreview };

export function Review({
  value,
  request,
  ready,
  back,
  accept,
}: {
  value: WorkflowDefinition;
  request: ReviewRequest;
  ready: boolean;
  back(): void;
  accept(): void;
}) {
  const save = request.kind === "save";
  return (
    <Dialog
      open
      title={save ? "저장 내용 확인" : "실행 미리 보기"}
      width={800}
      onOpenChange={(open) => {
        if (!open && !composing()) back();
      }}
      footer={
        <>
          <Button onClick={back}>돌아가기</Button>
          <Button
            variant="primary"
            disabled={!ready}
            onClick={() => {
              if (ready && !composing()) accept();
            }}
          >
            {save ? "확인하고 저장" : "확인하고 시작"}
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <h2>
          {show(value.name)} · 버전 {value.version + (save ? 1 : 0)}
        </h2>
        <small>워크플로 ID · {show(value.id)}</small>
        {!ready && <p role="alert">검토한 대상과 연결을 다시 확인하세요.</p>}
        <p>
          {save
            ? "이 버전의 단계와 지시만 저장합니다. 실행은 따로 시작합니다."
            : "지금 이 버전으로 새 실행을 시작합니다. 대기와 분기, 기록은 바로 진행할 수 있습니다. 새 작업과 이어서 지시, 검사는 단계마다 한 번 더 확인합니다."}
        </p>
        <small>
          {needsNote} {sharingNote}
        </small>
        {value.steps.map((step, i) => (
          <section className={s.card} key={step.id}>
            <h3>
              {stepName(value.steps, step.id)} · {kinds[step.action.type]}
            </h3>
            <StepSummary
              definition={value}
              step={step}
              binding={request.kind === "preview" ? request.preview.bindings[i] : undefined}
            />
          </section>
        ))}
        <small>{visibleTrustNote}</small>
      </div>
    </Dialog>
  );
}
