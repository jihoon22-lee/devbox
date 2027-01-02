import type { AgentTask, AutomationTrigger, WorkflowRun } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { stateLabel } from "../agents/model";
import { resultLabel } from "../runs/runPresentation";
import { type AutomationDraft, selectableSteps, transfers } from "./automation";
import { kinds } from "./graph";
import { dependencyText, sharingNote, show, stepLabels, stepName, time } from "./model";
import type { AutomationData } from "./useAutomationData";
import s from "./Workflow.module.css";

type Fields = { input: AutomationDraft; patch(value: Partial<AutomationDraft>): void };
const taskLabel = (task: AgentTask) =>
  [show(task.title), stateLabel(task.state), show(task.workdir), show(task.id)].join(" · ");

function triggerOf(value: string): AutomationTrigger {
  switch (value) {
    case "pass":
    case "fail":
      return { type: "check", success: value === "pass", runId: "" };
    case "prerequisite":
      return { type: "prerequisite", task: "" };
    case "delegation":
      return { type: "delegation", child: "" };
    case "usageReset":
      return { type: "usageReset" };
    default:
      return { type: "atTime" };
  }
}

export function FollowUpFields({ input, patch, data, fixed }: Fields & { data: AutomationData; fixed: boolean }) {
  const { trigger, task } = input;
  const kind = trigger.type === "check" ? (trigger.success ? "pass" : "fail") : trigger.type;
  const source = trigger.type === "delegation" ? trigger.child : trigger.type === "prerequisite" ? trigger.task : "";
  return (
    <>
      <h3>한 번만 이어서 지시</h3>
      <label>
        지시를 받을 대화
        <select
          aria-label="지시를 받을 대화"
          disabled={fixed}
          value={task}
          onChange={(e) => patch({ task: e.target.value, trigger: triggerOf(kind) })}
        >
          <option value="">다음 지시를 기다리는 대화 선택</option>
          {task && !data.target && <option value={task}>상태 확인 필요 · {show(task)}</option>}
          {data.targets.map((t) => (
            <option key={t.id} value={t.id}>
              {taskLabel(t)}
            </option>
          ))}
        </select>
      </label>
      {task && !data.target && (
        <small className={s.notice}>
          이 대화에서 이어서 지시할 수 있는지 확인하세요. 열려 있고 다음 지시를 기다리는 프로젝트 대화만 가능합니다.
        </small>
      )}
      <label>
        보낼 고정 지시
        <textarea rows={4} value={input.instruction} onChange={(e) => patch({ instruction: e.target.value })} />
      </label>
      <small>여기에 입력한 지시 한 건만 보냅니다. 대화의 초안은 그대로 둡니다. 비밀 값과 / 명령은 넣지 마세요.</small>
      <label>
        시작 조건
        <select aria-label="시작 조건" value={kind} onChange={(e) => patch({ trigger: triggerOf(e.target.value) })}>
          <option value="atTime">정해진 시각</option>
          <option value="pass">검사 성공</option>
          <option value="fail">검사 실패</option>
          <option value="prerequisite">다른 대화의 지시 완료</option>
          <option value="delegation">맡긴 작업의 결과 도착</option>
          <option value="usageReset">사용량 초기화</option>
        </select>
      </label>
      {trigger.type === "check" && (
        <>
          <label>
            진행 중인 검사
            <select
              aria-label="진행 중인 검사"
              value={trigger.runId}
              onChange={(e) => patch({ trigger: { ...trigger, runId: e.target.value } })}
            >
              <option value="">같은 프로젝트에서 실행 중인 검사 선택</option>
              {trigger.runId && !data.selected && (
                <option value={trigger.runId}>상태 확인 필요 · {show(trigger.runId)}</option>
              )}
              {data.choices.map((r) => (
                <option key={r.id} value={r.id}>
                  {show(r.defId)} · {resultLabel(r)} · {time(r.startedMs)} · {show(r.id)}
                </option>
              ))}
            </select>
          </label>
          {data.selected && <small>실행 시도 · {show(data.selected.attemptId ?? "")}</small>}
          <small>
            선택한 실행 시도의 검사 근거가 유효할 때만 진행합니다. 작업 폴더나 검사 내용이 바뀌면 보류합니다.
          </small>
          {trigger.runId && !data.verified && !data.checking && (
            <small className={s.notice}>현재 실행 시도나 검사 시작 시점의 근거를 확인하지 못했습니다.</small>
          )}
        </>
      )}
      {(trigger.type === "prerequisite" || trigger.type === "delegation") && (
        <>
          <label>
            {trigger.type === "prerequisite" ? "기다릴 대화" : "맡긴 작업"}
            <select
              aria-label={trigger.type === "prerequisite" ? "기다릴 대화" : "맡긴 작업"}
              value={source}
              onChange={(e) =>
                patch({
                  trigger:
                    trigger.type === "prerequisite"
                      ? { type: trigger.type, task: e.target.value }
                      : { type: trigger.type, child: e.target.value },
                })
              }
            >
              <option value="">대상 선택</option>
              {source && !data.source && <option value={source}>상태 확인 필요 · {show(source)}</option>}
              {data.sources.map((t) => (
                <option key={t.id} value={t.id}>
                  {taskLabel(t)}
                </option>
              ))}
            </select>
          </label>
          <small>
            {trigger.type === "prerequisite"
              ? "같은 프로젝트의 다른 대화에서 지금 진행 중인 지시 하나의 결과를 기다립니다."
              : "이 대화에서 직접 맡긴 작업이 허용 이후에 보낸 결과만 확인합니다."}
          </small>
        </>
      )}
      {trigger.type === "usageReset" && (
        <small>도구가 직접 알린 사용량 초기화 시각이 허용 기간 안에 있어야 합니다. 추정 시각은 쓰지 않습니다.</small>
      )}
    </>
  );
}

export function ScopeFields({ input, patch, run }: Fields & { run: WorkflowRun }) {
  const choices = selectableSteps(run);
  const selected = choices.filter((s) => input.steps.includes(s.id));
  const sharing = selected.filter(transfers);
  return (
    <>
      <h3>
        {show(run.definition.name)} · 버전 {run.definition.version}
      </h3>
      <small>
        단계별로 직접 허용하세요. 이미 조건을 충족한 단계는 허용 직후 시작할 수 있습니다. 사용자 확인은 항상 직접
        답합니다.
      </small>
      {!choices.length && <p role="status">지금 자동 실행을 허용할 수 있는 작업이나 검사가 없습니다.</p>}
      {choices.map((step) => {
        const name = stepName(run.definition.steps, step.id);
        const progress = run.steps.find((p) => p.step === step.id)!;
        const checked = input.steps.includes(step.id);
        return (
          <div className={s.card} key={step.id}>
            <label className={s.line}>
              <input
                type="checkbox"
                aria-label={name + " 자동 실행"}
                checked={checked}
                onChange={() =>
                  patch({
                    steps: checked ? input.steps.filter((id) => id !== step.id) : [...input.steps, step.id],
                    allowTransfer: false,
                  })
                }
              />
              <strong>
                {name} · {kinds[step.action.type]}
              </strong>
              <small>{stepLabels[progress.state]}</small>
            </label>
            <small>{dependencyText(run.definition.steps, step)}</small>
          </div>
        );
      })}
      {!!sharing.length && (
        <div className={s.card}>
          <strong>결과 전달 범위</strong>
          <small>{sharingNote}</small>
          {sharing.map((step) => {
            const a = step.action;
            return (
              "share" in a && (
                <p key={step.id}>
                  {a.share.map((key) => stepName(run.definition.steps, key)).join(", ")} →{" "}
                  {stepName(run.definition.steps, step.id)}
                </p>
              )
            );
          })}
          <label className={s.line}>
            <input
              type="checkbox"
              checked={input.allowTransfer}
              onChange={(e) => patch({ allowTransfer: e.target.checked })}
            />
            선택한 결과 전달 허용
          </label>
        </div>
      )}
      {!!choices.length && (
        <label>
          모델 호출 한도
          <select
            aria-label="모델 호출 한도"
            value={input.maxCalls}
            onChange={(e) => patch({ maxCalls: Number(e.target.value) })}
          >
            {[1, 2, 3].map((n) => (
              <option key={n} value={n}>
                {n}회
              </option>
            ))}
          </select>
        </label>
      )}
      {selected.filter((step) => step.action.type !== "check").length > input.maxCalls && (
        <small className={s.notice}>선택한 단계가 호출 한도보다 많습니다. 한도에 이르면 더 진행하지 않습니다.</small>
      )}
    </>
  );
}

export function Timing({ input, patch, required }: Fields & { required: boolean }) {
  return (
    <>
      <div className={s.grid}>
        <label>
          이 시각부터 {required ? "· 필수" : "· 선택"}
          <input
            type="datetime-local"
            aria-label="이 시각부터"
            required={required}
            value={input.notBefore}
            onChange={(e) => patch({ notBefore: e.target.value })}
          />
        </label>
        <label>
          허용 기간(분)
          <input
            type="number"
            min={1}
            max={1440}
            step={1}
            value={input.minutes || ""}
            onChange={(e) => patch({ minutes: Number(e.target.value) })}
          />
        </label>
      </div>
      <div className={s.line}>
        {[1, 6, 24].map((n) => (
          <Button key={n} size="sm" onClick={() => patch({ minutes: n * 60 })}>
            {n}시간
          </Button>
        ))}
        <small>이 PC의 현지 시각입니다. 미리 보기부터 최대 24시간 안에 만료됩니다.</small>
      </div>
    </>
  );
}
