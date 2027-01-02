import { useState } from "react";
import type { AutomationGrant, WorkflowRun } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { Button } from "../../ui";
import { limits } from "./AutomationReview";
import { phaseLabels, reasons, triggerLabel } from "./automation";
import { show, stepLabels, stepName, time } from "./model";
import type { AutomationData } from "./useAutomationData";
import s from "./Workflow.module.css";

function Receipts({ grant }: { grant: AutomationGrant }) {
  const { request, observation, deliveries } = grant;
  const { scope } = request;
  const query = useRpcQuery("workflows.run", { id: grant.runId }, { refetchOnMount: "always" });
  const run = query.data?.id === grant.runId && !query.error ? query.data : undefined;
  const label = (key: string) => (run ? stepName(run.definition.steps, key) : show(key));
  return (
    <div className={s.group}>
      {run && (
        <p>
          {show(run.definition.name)} · 버전 {run.definition.version}
        </p>
      )}
      <small>
        허용 ID · {show(grant.id)} · 버전 {grant.version}
      </small>
      <small>
        실행 ID · {show(grant.runId)} · {time(grant.updatedMs)} 변경
      </small>
      {limits(request)}
      {scope.type === "task" ? (
        <>
          <small>대화 · {show(scope.task)}</small>
          {scope.trigger.type === "usageReset" && <p>사용량 초기화 · {time(observation.point)}</p>}
          <pre>{show(scope.instruction)}</pre>
        </>
      ) : (
        <p>선택한 단계 · {scope.steps.map(label).join(", ")}</p>
      )}
      {query.error && <small role="alert">해당 실행의 단계 이름을 확인할 수 없습니다.</small>}
      <h3>접수 내역 · {deliveries.length}건</h3>
      {deliveries.map((entry) => (
        <div className={s.card} key={entry.requestId}>
          <div className={s.spread}>
            <strong>{label(entry.step)}</strong>
            <span>{stepLabels[entry.state]}</span>
          </div>
          <p>
            {time(entry.atMs)} · {entry.modelCall ? "모델 호출" : "검사"}
          </p>
          <small>요청 ID · {show(entry.requestId)}</small>
          <small>발생 원인 · {show(entry.cause)}</small>
        </div>
      ))}
    </div>
  );
}

function GrantRow({
  grant,
  run,
  data,
  blocked,
  revoke,
}: {
  grant: AutomationGrant;
  run?: WorkflowRun;
  data: AutomationData;
  blocked: boolean;
  revoke(grant: AutomationGrant): void;
}) {
  const [open, expand] = useState(false);
  const { scope, maxCalls } = grant.request;
  const matching = run?.id === grant.runId ? run : undefined;
  const task = scope.type === "task" ? data.all.find((t) => t.id === scope.task) : undefined;
  const armed = grant.phase === "armed";
  const pending = grant.deliveries.filter((d) => ["dispatching", "running"].includes(d.state)).length;
  const unresolved = grant.deliveries.some((d) => d.state === "unconfirmed");
  const remaining = armed ? Math.max(0, maxCalls - grant.used) : 0;
  return (
    <article className={s.card} data-pending={armed}>
      <div className={s.spread}>
        <strong>
          {scope.type === "task"
            ? (task ? show(task.title) : "후속 지시 한 건") + " · " + triggerLabel(scope.trigger)
            : (matching ? show(matching.definition.name) : "워크플로") + " · 단계 " + scope.steps.length + "개"}
        </strong>
        <span>{phaseLabels[grant.phase]}</span>
        {armed && (
          <Button size="sm" variant="danger" disabled={blocked || !data.stable} onClick={() => revoke(grant)}>
            허용 철회
          </Button>
        )}
      </div>
      <small>
        {time(grant.acceptedMs)} 허용 · {time(grant.request.expiresMs)} 만료
      </small>
      <p>
        모델 호출 {grant.used} / {maxCalls}회 · 남은 호출 {remaining}회 · 접수 후 진행 중 {pending}건
      </p>
      <p className={s.text}>{show(grant.observation.detail)}</p>
      {grant.request.notBeforeMs !== null && <small>시작 가능 시각 · {time(grant.request.notBeforeMs)}</small>}
      {grant.reason && <p className={s.notice}>{reasons[grant.reason]}</p>}
      {grant.phase === "held" && <p>자동으로 다시 시작하지 않습니다. 실행과 대화를 직접 확인하세요.</p>}
      {(unresolved || grant.phase === "unconfirmed") && (
        <p role="alert">처리 여부가 불분명한 요청이 있습니다. 같은 지시를 다시 보내기 전에 결과를 확인하세요.</p>
      )}
      <details onToggle={(e) => expand(e.currentTarget.open)}>
        <summary>허용 범위와 접수 내역 보기</summary>
        {open && <Receipts grant={grant} />}
      </details>
    </article>
  );
}

export type History = { global: boolean; before: string | null };

export function GrantHistory({
  data,
  run,
  task,
  history,
  change,
  blocked,
  revoke,
}: {
  data: AutomationData;
  run?: WorkflowRun;
  task: string;
  history: History;
  change(page: History): void;
  blocked: boolean;
  revoke(grant: AutomationGrant): void;
}) {
  const { grants } = data;
  return (
    <section className={s.group}>
      <div className={s.spread}>
        <h2>허용 내역</h2>
        {(run || task) && (
          <Button size="sm" disabled={blocked} onClick={() => change({ global: !history.global, before: null })}>
            {history.global ? (run ? "이 실행만 보기" : "이 대화만 보기") : "전체 내역 보기"}
          </Button>
        )}
      </div>
      {!grants && data.online && !data.listingError && <p role="status">허용 내역 읽는 중…</p>}
      {grants?.items.length === 0 && <p>이 범위에 자동 실행 허용 내역이 없습니다.</p>}
      {grants?.items.map((g) => (
        <GrantRow key={g.id} grant={g} run={run} data={data} blocked={blocked} revoke={revoke} />
      ))}
      <div className={s.line}>
        {history.before && (
          <Button disabled={blocked} onClick={() => change({ ...history, before: null })}>
            최근 허용 보기
          </Button>
        )}
        {grants?.next && (
          <Button disabled={blocked || !data.stable} onClick={() => change({ ...history, before: grants.next })}>
            이전 허용 더 보기
          </Button>
        )}
      </div>
    </section>
  );
}
