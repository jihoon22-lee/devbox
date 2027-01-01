import type { KeyboardEvent } from "react";
import type { AutomationGrant, AutomationPreview, AutomationRequest } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { visibleTrustNote } from "../projects/visibleTrustText";
import { triggerLabel } from "./automation";
import { kinds } from "./graph";
import { needsNote, sharingNote, show, stepName, time } from "./model";
import { StepSummary } from "./Review";
import type { AutomationData } from "./useAutomationData";
import s from "./Workflow.module.css";

export type Decision =
  | { kind: "approve"; value: AutomationPreview; at: number; stamp: string }
  | { kind: "revoke"; value: AutomationGrant; stamp: string };

export function limits(request: AutomationRequest) {
  return (
    <dl>
      <dt>시작 가능 시각</dt>
      <dd>{request.notBeforeMs === null ? "허용 직후부터" : time(request.notBeforeMs)}</dd>
      <dt>만료 시각</dt>
      <dd>{time(request.expiresMs)}</dd>
      <dt>모델 호출</dt>
      <dd>최대 {request.maxCalls}회</dd>
      <dt>결과 전달</dt>
      <dd>{request.allowTransfer ? "선택한 선행 결과만" : "전달하지 않음"}</dd>
    </dl>
  );
}

function Summary({ value, data }: { value: AutomationPreview; data: AutomationData }) {
  const { request, run, observation } = value;
  const { scope } = request;
  const workflow = scope.type === "workflow";
  const selected = run.definition.steps.filter((step) => !workflow || scope.steps.includes(step.id));
  const immediate =
    workflow &&
    request.notBeforeMs === null &&
    selected.some(
      (step) => !step.needs.length || run.steps.some((row) => row.step === step.id && row.state === "awaiting"),
    );
  return (
    <>
      <h2>{workflow ? show(run.definition.name) + " · 버전 " + run.definition.version : "한 번만 이어서 지시"}</h2>
      <small>{workflow ? "실행 ID · " + show(run.id) : "대화 · " + show(data.target?.title ?? scope.task)}</small>
      <div className={s.card}>
        <strong>{workflow ? "선택한 단계의 조건" : triggerLabel(scope.trigger)}</strong>
        {data.source && (
          <p>
            기다릴 작업 · {show(data.source.title)} · {show(data.source.id)}
          </p>
        )}
        {data.selected && (
          <p>
            검사 · {show(data.selected.defId)} · 실행 시도 {show(data.selected.attemptId ?? "")}
          </p>
        )}
        {scope.type === "task" && scope.trigger.type === "usageReset" && (
          <p>사용량 초기화 · {time(observation.point)}</p>
        )}
        <p className={s.text}>{show(observation.detail)}</p>
        {immediate && <strong className={s.notice}>이미 조건을 충족한 단계는 허용 즉시 시작할 수 있습니다.</strong>}
        {limits(request)}
      </div>
      <small>
        이 PC의 현지 시각입니다. 자동 실행은 한 번에 두 건까지 진행합니다. 호출 한도는 결제 금액을 제한하지 않습니다.
      </small>
      {workflow && <small>{needsNote} 사용자 확인 단계는 자동으로 승인하지 않습니다.</small>}
      {request.allowTransfer && <p>{sharingNote} 아직 나오지 않은 결과는 같은 범위 안에서 실행 직전에 확인합니다.</p>}
      {selected.map((step) => {
        const binding = run.bindings.find((b) => b.step === step.id);
        return (
          <section key={step.id} className={s.card}>
            <h3>
              {stepName(run.definition.steps, step.id)} · {kinds[step.action.type]}
            </h3>
            <StepSummary definition={run.definition} step={step} binding={binding} run={run} />
          </section>
        );
      })}
      <p>
        이 내용만 허용합니다. 대상이나 대화가 달라지면 보류합니다. 처리 여부가 불분명한 요청은 다시 보내지 않습니다.
      </p>
      <small>{visibleTrustNote}</small>
    </>
  );
}

function blockEnter(e: KeyboardEvent<HTMLButtonElement>) {
  if (e.key === "Enter" || e.nativeEvent.isComposing || composing()) e.preventDefault();
}

function RevokedSteps({ value, data }: { value: AutomationGrant; data: AutomationData }) {
  const scope = value.request.scope;
  const current = data.snapshot?.id === value.runId ? data.snapshot : undefined;
  const lookup = useRpcQuery(
    "workflows.run",
    { id: value.runId },
    {
      enabled: !current && scope.type === "workflow",
      refetchOnMount: "always",
    },
  );
  if (scope.type !== "workflow") return null;
  const run = current ?? (lookup.data?.id === scope.run && !lookup.isError ? lookup.data : undefined);
  return (
    <section className={s.card}>
      {run && (
        <strong>
          {show(run.definition.name)} · 버전 {run.definition.version}
        </strong>
      )}
      <small>
        실행 ID · {show(scope.run)} · 허용 당시 변경 번호 {scope.change}
      </small>
      <h3>허용한 단계</h3>
      <ul>
        {scope.steps.map((key) => (
          <li key={key}>
            {run && stepName(run.definition.steps, key) + " · "}단계 ID {show(key)}
          </li>
        ))}
      </ul>
    </section>
  );
}

export function AutomationReview({
  decision,
  data,
  ready,
  accept,
  back,
}: {
  decision: Decision;
  data: AutomationData;
  ready: boolean;
  accept(): void;
  back(): void;
}) {
  const consent = decision.kind === "approve";
  return (
    <Dialog
      open
      width={760}
      title={consent ? "자동 실행 허용 확인" : "허용 철회 확인"}
      onOpenChange={(open) => {
        if (!open && !composing()) back();
      }}
      footer={
        <>
          <Button onClick={back}>돌아가기</Button>
          <Button
            variant={consent ? "primary" : "danger"}
            disabled={!ready}
            onKeyDown={blockEnter}
            onClick={() => {
              if (ready && !composing()) accept();
            }}
          >
            {consent ? "확인하고 자동 실행 허용" : "자동 실행 철회"}
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        {!ready && <p role="alert">시각이나 대상의 현재 상태를 다시 확인하세요.</p>}
        {decision.kind === "approve" ? (
          <Summary value={decision.value} data={data} />
        ) : (
          <>
            <h2>{decision.value.request.scope.type === "task" ? "후속 지시 한 건" : "워크플로 단계 자동 실행"}</h2>
            <p className={s.text}>{show(decision.value.observation.detail)}</p>
            <small>
              허용 ID · {show(decision.value.id)} · {time(decision.value.acceptedMs)}
            </small>
            <RevokedSteps value={decision.value} data={data} />
            {limits(decision.value.request)}
            {decision.value.request.scope.type === "task" && (
              <>
                <small>대화 · {show(decision.value.request.scope.task)}</small>
                <pre>{show(decision.value.request.scope.instruction)}</pre>
              </>
            )}
            <p>
              남은 자동 실행 허용을 철회합니다. 이미 접수된 지시나 실행은 중단되지 않습니다. 같은 허용을 되살릴 수
              없습니다.
            </p>
          </>
        )}
      </div>
    </Dialog>
  );
}
