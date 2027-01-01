import { lazy, Suspense, useEffect, useState } from "react";
import type { AutomationGrant, WorkflowProgress, WorkflowRun } from "../../rpc/gen/rpc";
import { mainWindow } from "../../shell/mainWindow";
import { Button } from "../../ui";
import { composing } from "../../workbench/input";
import { openTarget } from "../../workbench/open";
import { useDeleted, wasDeleted } from "../agents/history/deleted";
import { sendToNote, useSendToNote } from "../notes/sendToNote";
import { AutomationDialog } from "./AutomationDialog";
import { isDirect, phaseLabels } from "./automation";
import { kinds } from "./graph";
import { resultText, show, stateLabels, stepLabels, stepName, time } from "./model";
import { StepSummary } from "./Review";
import { type Control, RunControl } from "./RunControl";
import s from "./Workflow.module.css";

const CompareDialog = lazy(async () => ({ default: (await import("../agents/compare/CompareDialog")).CompareDialog }));

function RecordDraft({ text, close, ready }: { text: string; close(): void; ready: boolean }) {
  const [result, notify] = useState("");
  async function copy() {
    if (!mainWindow() || composing()) return;
    try {
      await navigator.clipboard.writeText(text);
      notify("노트 초안을 복사했습니다.");
    } catch {
      notify("복사하지 못했습니다. 표시된 초안을 선택해 복사하세요.");
    }
  }
  return (
    <div className={s.group}>
      <pre>{text}</pre>
      <div className={s.line}>
        <Button size="sm" onClick={() => void copy()}>
          노트 초안 복사
        </Button>
        <Button
          size="sm"
          disabled={!ready}
          onClick={() => {
            if (!ready || !mainWindow() || composing()) return;
            if (useSendToNote.getState().parcel) {
              notify("먼저 열어 둔 노트로 보내기 창을 마친 뒤 다시 누르세요.");
              return;
            }
            sendToNote({ text, sources: Promise.resolve([]) });
            close();
          }}
        >
          노트로 보내기
        </Button>
        {result && <small role="status">{result}</small>}
      </div>
    </div>
  );
}

function Links({ row, ready, close }: { row: WorkflowProgress; ready: boolean; close(): void }) {
  const { task, runId } = row;
  const deleted = useDeleted();
  const visit = (kind: "agent" | "run", id: string) => {
    if (!ready || composing() || (kind === "agent" && wasDeleted(id))) return;
    if (openTarget({ kind, id })) close();
  };
  if (!task && !runId) return null;
  return (
    <div className={s.line}>
      {task &&
        (deleted.has(task) ? (
          <small>기록을 지운 작업</small>
        ) : (
          <Button size="sm" disabled={!ready} onClick={() => visit("agent", task)}>
            작업 열기 · {show(task)}
          </Button>
        ))}
      {runId && (
        <Button size="sm" disabled={!ready} onClick={() => visit("run", runId)}>
          실행 열기 · {show(runId)}
        </Button>
      )}
    </div>
  );
}

function CompareResults({ run, ready, close }: { run: WorkflowRun; ready: boolean; close(): void }) {
  const deleted = useDeleted();
  const [selected, select] = useState<string[]>([]);
  const [comparison, compare] = useState<string[]>();
  const tasks = [...new Set(run.steps.flatMap((row) => (row.task && !deleted.has(row.task) ? [row.task] : [])))];
  if (tasks.length < 2) return null;
  const active = selected.filter((id) => tasks.includes(id));
  return (
    <section className={s.card}>
      <div className={s.spread}>
        <h3>결과 비교 · {active.length} / 4</h3>
        <Button
          disabled={!ready || active.length < 2}
          onClick={() => {
            if (ready && !composing() && !active.some(wasDeleted)) compare(active);
          }}
        >
          선택한 작업 비교
        </Button>
      </div>
      {tasks.map((id) => {
        const checked = active.includes(id);
        const step = run.steps.find((p) => p.task === id)!;
        return (
          <label key={id} className={s.line}>
            <input
              type="checkbox"
              checked={checked}
              disabled={!checked && active.length >= 4}
              onChange={() => select(checked ? active.filter((task) => task !== id) : [...active, id])}
            />
            {stepName(run.definition.steps, step.step)} · {show(id)}
          </label>
        );
      })}
      {comparison && (
        <Suspense fallback={<p role="status">비교 화면 여는 중…</p>}>
          <CompareDialog ids={comparison} close={() => compare(undefined)} onNavigate={close} />
        </Suspense>
      )}
    </section>
  );
}

export function WorkflowProgressView({
  run,
  grant,
  ready,
  reviewKey,
  busy,
  close,
  copy,
  submit,
}: {
  run: WorkflowRun;
  grant?: AutomationGrant;
  ready: boolean;
  reviewKey: string | null;
  busy: boolean;
  close(): void;
  copy(): void;
  submit(control: Control): void;
}) {
  const [request, ask] = useState<{ key: string; choice: Control }>();
  const [automation, manage] = useState(false);
  const direct = isDirect(run, grant);
  const scope = grant?.request.scope;
  const automated = (step: string) =>
    grant?.phase === "armed" && (scope?.type === "task" || (scope?.type === "workflow" && scope.steps.includes(step)));
  useEffect(() => {
    if (reviewKey === null) ask(undefined);
  }, [reviewKey]);
  const control = (choice: Control) => {
    if (ready && reviewKey && !composing()) ask({ choice, key: reviewKey });
  };
  const active = run.state === "active";
  const paused = run.state === "paused";
  const uncertain = run.state === "unconfirmed";
  const { definition } = run;
  const awaiting = run.steps.filter((row) => row.state === "awaiting").length;
  const completed = run.steps.filter((row) => ["success", "failure", "skipped", "unknown"].includes(row.state)).length;
  const executing = run.steps.filter(
    (row) => row.requestId && ["dispatching", "running", "unconfirmed"].includes(row.state),
  ).length;
  return (
    <div className={s.stack}>
      <div className={s.spread}>
        <h2>
          {show(definition.name)} · 버전 {definition.version}
        </h2>
        <div className={s.line}>
          <Button
            disabled={busy}
            onClick={() => {
              if (!composing()) manage(true);
            }}
          >
            자동 실행 관리
          </Button>
          {!direct && (
            <Button disabled={!ready} onClick={copy}>
              이 버전으로 사본 만들기
            </Button>
          )}
          {active && !direct && (
            <Button disabled={!ready} onClick={() => control({ kind: "pause" })}>
              멈추기
            </Button>
          )}
          {paused && !direct && (
            <Button disabled={!ready} onClick={() => control({ kind: "resume" })}>
              계속
            </Button>
          )}
          {!direct && (active || paused || uncertain) && (
            <Button variant="danger" disabled={!ready} onClick={() => control({ kind: "cancel" })}>
              실행 취소
            </Button>
          )}
        </div>
      </div>
      {grant && (
        <p>
          자동 실행 · {phaseLabels[grant.phase]} · 모델 호출 {grant.used} / {grant.request.maxCalls}회
        </p>
      )}
      {direct && <small>한 번만 이어서 지시하는 실행입니다. 남은 허용은 자동 실행 관리에서 철회하세요.</small>}
      <p role="status">
        {stateLabels[run.state]} · 끝난 단계 {completed} / {run.steps.length} · 확인 대기 {awaiting}
      </p>
      <small>
        실행 ID · {show(run.id)} · {time(run.createdMs)} 시작 · {time(run.updatedMs)} 변경
      </small>
      {uncertain && (
        <p role="alert">
          접수 여부나 결과를 확인할 수 없습니다. 자동으로 다시 보내지 않습니다. 연결된 작업과 실행을 확인하세요.
        </p>
      )}
      {paused && <p>진행을 멈췄습니다. 접수된 요청과 실제 결과를 살펴보고 계속하세요.</p>}
      {active && (
        <small>
          대화는 보낸 지시의 답변 결과를 기다립니다. 독립적인 작업과 검사는 전체 워크플로에서 한 번에 둘까지 진행합니다.
        </small>
      )}
      {executing >= 2 && <small>진행 중인 작업이나 검사가 끝나면 다음 요청을 승인할 수 있습니다.</small>}
      {run.steps.map((row, index) => {
        const step = definition.steps[index]!;
        const waiting = active && row.state === "awaiting";
        const failed = row.state === "failure" || row.state === "unknown" || row.state === "unconfirmed";
        const showActions = !direct && waiting && ["agent", "followUp", "check", "confirm"].includes(step.action.type);
        const summary = <StepSummary definition={definition} step={step} binding={run.bindings[index]} run={run} />;
        return (
          <section className={s.card} key={row.step} data-pending={waiting}>
            <div className={s.spread}>
              <h3>
                {stepName(definition.steps, row.step)} · {kinds[step.action.type]}
              </h3>
              <strong className={failed ? s.notice : undefined}>{stepLabels[row.state]}</strong>
            </div>
            {row.detail && <p className={s.text}>{show(row.detail)}</p>}
            {automated(row.step) && !row.requestId && (row.state === "pending" || waiting) && (
              <small className={s.notice}>
                {direct
                  ? "허용한 조건을 기다립니다."
                  : "자동 실행 허용 중입니다. 직접 승인하거나 거절하면 이 실행의 남은 자동 실행이 모두 보류됩니다."}
              </small>
            )}
            {waiting ? (
              summary
            ) : (
              <details>
                <summary>조건과 실행 내용</summary>
                {summary}
                <small>{resultText(row)}</small>
              </details>
            )}
            {row.requestId && (
              <small>
                요청 ID · {show(row.requestId)}
                {row.cause && " · " + (row.cause === "user" ? "직접 승인" : show(row.cause))}
              </small>
            )}
            {row.attemptId && <small>실행 시도 · {show(row.attemptId)}</small>}
            <Links row={row} ready={ready} close={close} />
            {row.draft && <RecordDraft text={row.draft} close={close} ready={ready} />}
            {showActions && (
              <div className={s.line}>
                <Button
                  variant="primary"
                  disabled={!ready || (executing >= 2 && step.action.type !== "confirm")}
                  onClick={() => control({ kind: "confirm", step: row.step, approve: true })}
                >
                  승인
                </Button>
                <Button disabled={!ready} onClick={() => control({ kind: "confirm", step: row.step, approve: false })}>
                  거절
                </Button>
              </div>
            )}
          </section>
        );
      })}
      <CompareResults run={run} ready={ready} close={close} />
      {automation && <AutomationDialog run={run} onClose={() => manage(false)} />}
      {!direct && request && request.key === reviewKey && !busy && (
        <RunControl
          run={run}
          hold={request.choice.kind === "confirm" ? !!automated(request.choice.step) : grant?.phase === "armed"}
          choice={request.choice}
          ready={ready}
          back={() => ask(undefined)}
          accept={() => {
            ask(undefined);
            submit(request.choice);
          }}
        />
      )}
    </div>
  );
}
