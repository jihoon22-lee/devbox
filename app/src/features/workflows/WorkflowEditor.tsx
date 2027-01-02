import { useState } from "react";
import type { WorkflowAction, WorkflowDefinition, WorkflowStep } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { composing } from "../../workbench/input";
import { addStep, checkDraft, kinds } from "./graph";
import { dependencyText, stepName } from "./model";
import { StepEditor } from "./StepEditor";
import s from "./Workflow.module.css";

function removeStep(steps: WorkflowStep[], id: string): WorkflowStep[] {
  return steps
    .filter((s) => s.id !== id)
    .map((step) => {
      let action = step.action;
      if ("share" in action) action = { ...action, share: action.share.filter((key) => key !== id) };
      if (action.type === "branch" && action.source === id) action = { ...action, source: "" };
      if (action.type === "check" && action.agentStep === id) action = { ...action, agentStep: null, definition: "" };
      return { ...step, needs: step.needs.filter((edge) => edge.step !== id), action };
    });
}

export function WorkflowEditor({
  value,
  modified,
  stale,
  ready,
  busy,
  set,
  copy,
  review,
}: {
  value: WorkflowDefinition;
  modified: boolean;
  stale: boolean;
  ready: boolean;
  busy: boolean;
  set(draft: WorkflowDefinition): void;
  copy(): void;
  review(action: "preview" | "save"): void;
}) {
  const { steps } = value;
  const [type, choose] = useState<WorkflowAction["type"]>("agent");
  const [id, select] = useState(steps[0]?.id);
  const current = steps.find((step) => step.id === id) ?? steps[0];
  const issue = checkDraft(value);
  const change = (step: WorkflowStep) => {
    const action = step.action;
    set({
      ...value,
      steps: steps.map((row) => {
        if (row.id === step.id) return step;
        // An agent test runs only in its selected source's own checkout.
        if (action.type === "agent" && row.action.type === "check" && row.action.agentStep === step.id)
          return { ...row, action: { ...row.action, projectId: action.projectId } };
        return row;
      }),
    });
  };
  const add = () => {
    if (composing() || steps.length >= 32) return;
    const step = addStep(steps, type);
    set({ ...value, steps: [...steps, step] });
    select(step.id);
  };
  return (
    <div className={s.group}>
      <div className={s.spread}>
        <h2>{value.version ? "버전 " + value.version + " 편집" : "새 워크플로"}</h2>
        <div className={s.line}>
          {value.version > 0 && (
            <Button disabled={busy} onClick={copy}>
              사본으로 편집
            </Button>
          )}
          <Button
            disabled={busy || !ready || stale || !modified || !!issue}
            variant={modified ? "primary" : "secondary"}
            onClick={() => review("save")}
          >
            저장 내용 확인
          </Button>
          <Button
            disabled={busy || !ready || stale || modified || !value.version || !!issue}
            variant={modified ? "secondary" : "primary"}
            onClick={() => review("preview")}
          >
            실행 미리 보기
          </Button>
        </div>
      </div>
      {stale && <p role="alert">저장된 버전이 바뀌었습니다. 입력을 사본으로 편집하거나 목록에서 다시 여세요.</p>}
      <small>
        저장한 버전만 시작할 수 있습니다. 새 버전을 저장해도 진행 중인 실행의 단계와 입력은 그대로 유지됩니다.
      </small>
      <fieldset className={s.fields} disabled={busy}>
        <label>
          워크플로 이름
          <input value={value.name} onChange={(e) => set({ ...value, name: e.target.value })} />
        </label>
        <div className={s.editor}>
          <div className={s.group}>
            <h3>단계 · {steps.length} / 32</h3>
            <div className={s.line}>
              <select
                aria-label="추가할 단계 종류"
                value={type}
                onChange={(e) => choose(e.target.value as WorkflowAction["type"])}
              >
                {Object.entries(kinds).map(([value, label]) => (
                  <option key={value} value={value}>
                    {label}
                  </option>
                ))}
              </select>
              <Button onClick={add} disabled={steps.length >= 32}>
                단계 추가
              </Button>
            </div>
            {!steps.length && <p>단계 종류를 고르고 추가하세요.</p>}
            <div className={s.stepList}>
              {steps.map((step) => (
                <Button
                  key={step.id}
                  aria-current={current === step ? "step" : undefined}
                  aria-label={stepName(steps, step.id) + " 편집"}
                  onClick={() => select(step.id)}
                >
                  <strong>{stepName(steps, step.id)}</strong>
                  <small>
                    {kinds[step.action.type]} · {dependencyText(steps, step)}
                  </small>
                </Button>
              ))}
            </div>
          </div>
          {current && (
            <StepEditor
              key={current.id}
              step={current}
              steps={steps}
              set={change}
              remove={() => {
                const next = removeStep(steps, current.id);
                const index = steps.indexOf(current);
                set({ ...value, steps: next });
                select((next[index] ?? next.at(-1))?.id);
              }}
            />
          )}
        </div>
      </fieldset>
      {issue && <p role="status">{issue}</p>}
    </div>
  );
}
