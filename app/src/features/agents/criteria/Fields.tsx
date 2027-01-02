import { useId } from "react";
import type { CompletionCriterion, CriterionSource } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import { useAgentSummary } from "../AgentData";
import s from "./Criteria.module.css";
import { criteriaProblem, initialSource, limit, sources } from "./model";

export function CriteriaFields({
  items,
  onChange,
  disabled,
  creating,
}: {
  items: CompletionCriterion[];
  onChange: (items: CompletionCriterion[]) => void;
  disabled?: boolean;
  creating?: boolean;
}) {
  const tasks = useAgentSummary()?.tasks;
  const list = useId();
  const problem = criteriaProblem(items);
  const patch = (at: number, next: Partial<CompletionCriterion>) =>
    onChange(items.map((item, i) => (at === i ? { ...item, ...next } : item)));
  return (
    <fieldset className={s.fields} disabled={disabled}>
      <legend>완료 조건</legend>
      {items.length > 0 && <p>조건은 진행 상황을 확인할 때 씁니다. 검사 실행과 작업 종료는 직접 선택하세요.</p>}
      {items.map(({ label, source }, i) => {
        const n = `${i + 1}번`;
        const set = (source: CriterionSource) => patch(i, { source });
        return (
          <div className={s.row} key={i}>
            <div className={s.line}>
              <label className={s.label}>
                {n} 조건
                <input
                  value={label}
                  onChange={(e) =>
                    patch(i, {
                      label: e.target.value,
                      source:
                        source.kind === "manual" || source.kind === "review" ? initialSource(source.kind) : source,
                    })
                  }
                />
              </label>
              <label>
                확인 방법
                <select
                  aria-label={`${n} 확인 방법`}
                  value={source.kind}
                  onChange={(e) => set(initialSource(e.target.value as CriterionSource["kind"]))}
                >
                  {Object.entries(sources).map(([key, text]) => (
                    <option key={key} value={key}>
                      {text}
                    </option>
                  ))}
                </select>
              </label>
              <Button size="sm" aria-label={`${n} 조건 빼기`} onClick={() => onChange(items.filter((_, j) => j !== i))}>
                빼기
              </Button>
            </div>
            {source.kind === "check" && (
              <label>
                검사 정의 ID
                <input
                  aria-label={`${n} 검사 정의 ID`}
                  value={source.definition}
                  onChange={(e) => set({ kind: "check", definition: e.target.value })}
                />
              </label>
            )}
            {source.kind === "result" && (
              <label>
                결과를 받을 작업 ID
                <input
                  aria-label={`${n} 결과를 받을 작업 ID`}
                  list={list}
                  value={source.task}
                  onChange={(e) => set({ kind: "result", task: e.target.value })}
                />
              </label>
            )}
            {!creating && source.kind === "manual" && (
              <label>
                <input
                  type="checkbox"
                  aria-label={`${n} 직접 확인`}
                  checked={source.checked}
                  onChange={(e) => set({ kind: "manual", checked: e.target.checked })}
                />{" "}
                직접 확인함
              </label>
            )}
            {!creating && source.kind === "review" && (
              <label>
                <input
                  type="checkbox"
                  aria-label={`${n} 검토`}
                  checked={source.reviewed}
                  onChange={(e) => set({ kind: "review", reviewed: e.target.checked })}
                />{" "}
                검토 마침
              </label>
            )}
          </div>
        );
      })}
      {items.some((item) => item.source.kind === "result") && (
        <datalist id={list}>
          {tasks?.map((task) => (
            <option key={task.id} value={task.id} label={task.title} />
          ))}
        </datalist>
      )}
      {problem && <p role="alert">{problem}</p>}
      <Button
        size="sm"
        disabled={items.length >= limit}
        onClick={() => onChange([...items, { label: "", source: initialSource("manual") }])}
      >
        조건 추가
      </Button>
    </fieldset>
  );
}
