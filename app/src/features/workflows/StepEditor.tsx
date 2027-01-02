import { useState } from "react";
import type { WorkflowAction, WorkflowStep, WorkflowWhen } from "../../rpc/gen/rpc";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { ActionFields } from "./ActionFields";
import { conditions, emptyAction, kinds, prerequisites } from "./graph";
import { needsNote, sharingNote, stepName } from "./model";
import s from "./Workflow.module.css";

type StepProps = {
  step: WorkflowStep;
  steps: WorkflowStep[];
  set(step: WorkflowStep): void;
};

function Dependencies({ step, steps, set }: StepProps) {
  const used = new Set(step.needs.map((edge) => edge.step));
  const available = steps.filter((s) => s.id !== step.id && !prerequisites(steps, s).path.has(step.id));
  if (step.action.type === "branch") {
    return (
      <>
        <label>
          결과를 전할 단계
          <select
            aria-label="결과를 전할 단계"
            value={step.action.source}
            onChange={(e) => {
              const source = e.target.value;
              set({
                ...step,
                action: { type: "branch", source },
                needs: source ? [{ step: source, on: "settled" }] : [],
              });
            }}
          >
            <option value="">앞 단계 선택</option>
            {available.map(({ id }) => (
              <option key={id} value={id}>
                {stepName(steps, id)}
              </option>
            ))}
          </select>
        </label>
        <small>
          한 단계의 결과를 그대로 전합니다. 이어질 단계마다 이 단계가 성공, 실패 또는 결과를 알 수 없을 때를 선택하세요.
        </small>
      </>
    );
  }
  const choices = available.filter((s) => !used.has(s.id));
  return (
    <div className={s.group}>
      <h3>앞 단계 조건</h3>
      {!step.needs.length && <small>다른 단계를 기다리지 않고 워크플로를 시작할 때 준비합니다.</small>}
      {step.needs.map((edge) => {
        const name = stepName(steps, edge.step);
        return (
          <div className={s.line} key={edge.step}>
            <span>{name}</span>
            <select
              aria-label={name + " 조건"}
              value={edge.on}
              onChange={(e) => {
                const on = e.target.value as WorkflowWhen;
                set({ ...step, needs: step.needs.map((row) => (row === edge ? { ...edge, on } : row)) });
              }}
            >
              {Object.entries(conditions).map(([on, label]) => (
                <option key={on} value={on}>
                  {label}
                </option>
              ))}
            </select>
            <Button
              size="sm"
              aria-label={name + " 조건 제거"}
              onClick={() => set({ ...step, needs: step.needs.filter((row) => row !== edge) })}
            >
              제거
            </Button>
          </div>
        );
      })}
      {!!choices.length && (
        <select
          aria-label="앞 단계 추가"
          value=""
          onChange={(e) => {
            const id = e.target.value;
            if (id) set({ ...step, needs: [...step.needs, { step: id, on: "success" }] });
          }}
        >
          <option value="">앞 단계 추가…</option>
          {choices.map(({ id }) => (
            <option key={id} value={id}>
              {stepName(steps, id)}
            </option>
          ))}
        </select>
      )}
      {!!step.needs.length && <small>{needsNote}</small>}
    </div>
  );
}

function Sharing({ step, steps, set, path }: StepProps & { path: Map<string, WorkflowWhen> }) {
  const a = step.action;
  if (!("share" in a)) return null;
  const choices = steps.filter((item) => path.has(item.id)).map((item) => item.id);
  const keys = [...new Set([...choices, ...a.share])];
  if (!keys.length && a.type !== "record") return null;
  return (
    <div className={s.group}>
      <h3>
        {a.type === "record" ? "기록할 결과" : "함께 전달할 결과"} · {a.share.length} / 8
      </h3>
      <small>{sharingNote}</small>
      {!keys.length && <small>먼저 앞 단계 조건을 추가하세요.</small>}
      {keys.map((id) => {
        const checked = a.share.includes(id);
        return (
          <label key={id} className={s.line}>
            <input
              type="checkbox"
              checked={checked}
              disabled={!checked && a.share.length >= 8}
              onChange={() => {
                const share = checked ? a.share.filter((key) => key !== id) : [...a.share, id];
                set({ ...step, action: { ...a, share } });
              }}
            />
            {stepName(steps, id)}
            {!path.has(id) && <span className={s.notice}>앞 단계에서 빠졌습니다. 선택을 해제하세요.</span>}
          </label>
        );
      })}
    </div>
  );
}

export function StepEditor({ step, steps, set, remove }: StepProps & { remove(): void }) {
  const { path } = prerequisites(steps, step);
  const [confirm, ask] = useState<WorkflowAction["type"] | "remove">();
  const dependents = steps.filter((s) => s.needs.some((e) => e.step === step.id));
  const label = stepName(steps, step.id);
  function apply() {
    if (!confirm || composing()) return;
    ask(undefined);
    if (confirm === "remove") {
      remove();
      return;
    }
    const action = emptyAction(confirm);
    set({ ...step, action, needs: action.type === "branch" ? [] : step.needs });
  }
  return (
    <section className={s.card} aria-label="선택한 단계 편집">
      <div className={s.spread}>
        <h3>{label}</h3>
        <Button size="sm" variant="danger" onClick={() => ask("remove")}>
          단계 삭제
        </Button>
      </div>
      <div className={s.grid}>
        <label>
          단계 이름
          <input value={step.label} onChange={(e) => set({ ...step, label: e.target.value })} />
        </label>
        <label>
          단계 종류
          <select
            aria-label="단계 종류"
            value={step.action.type}
            onChange={(e) => ask(e.target.value as WorkflowAction["type"])}
          >
            {Object.entries(kinds).map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
        </label>
      </div>
      <Dependencies step={step} steps={steps} set={set} />
      <ActionFields action={step.action} steps={steps} path={path} set={(action) => set({ ...step, action })} />
      <Sharing step={step} steps={steps} path={path} set={set} />
      {confirm && (
        <Dialog
          open
          title={confirm === "remove" ? "단계 삭제" : "단계 종류 변경"}
          onOpenChange={(open) => {
            if (!open) ask(undefined);
          }}
          footer={
            <>
              <Button onClick={() => ask(undefined)}>돌아가기</Button>
              <Button variant="danger" onClick={apply}>
                {confirm === "remove" ? "이 단계 삭제" : "종류 변경"}
              </Button>
            </>
          }
        >
          <p className={s.text}>{label}</p>
          {confirm === "remove" ? (
            <p>이 단계와 이 단계를 기다리는 조건을 지웁니다. 이어진 단계가 더 일찍 시작할 수 있습니다.</p>
          ) : (
            <p>
              {kinds[confirm]} 단계로 바꾸면 지금 단계의 입력이 사라집니다. 바꾼 뒤 앞 단계 조건과 전달할 결과를
              확인하세요.
            </p>
          )}
          {!!dependents.length && (
            <p>이 단계를 기다리는 단계 · {dependents.map((s) => stepName(steps, s.id)).join(", ")}</p>
          )}
        </Dialog>
      )}
    </section>
  );
}
