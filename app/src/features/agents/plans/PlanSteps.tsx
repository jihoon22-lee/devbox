import type { PlanProgress, PlanStep, TaskPlan } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { Button } from "../../../ui";
import { shown } from "../chat/unseen";
import s from "./WorkPlan.module.css";

const words: Record<PlanProgress, string> = {
  pending: "대기",
  inProgress: "진행 중",
  completed: "완료",
  failed: "실패",
  skipped: "건너뜀",
};
const bytes = (s: string) => new TextEncoder().encode(s).length;

export function problem(steps: PlanStep[]) {
  if (steps.length > 64) return "단계를 64개까지 저장할 수 있습니다.";
  if (steps.some((item) => !item.text.trim())) return "빈 단계의 내용을 적거나 해당 단계를 삭제하세요.";
  if (steps.some((item) => bytes(item.text) > 1024)) return "한 단계의 내용을 1,024바이트 이내로 줄이세요.";
  if (steps.reduce((n, item) => n + bytes(item.text), 0) > 32768)
    return "모든 단계의 내용을 합해 32 KiB 이내로 줄이세요.";
}

export function StepList({ steps }: { steps: PlanStep[] }) {
  if (!steps.length) return <p>저장한 단계가 없습니다.</p>;
  return (
    <ol className={s.list}>
      {steps.map(({ text, status }, index) => (
        <li className={s.step} key={index}>
          <span data-status={status}>{words[status]}</span>
          <span>{shown(text)}</span>
        </li>
      ))}
    </ol>
  );
}

export function StepEditor({
  steps,
  change,
  disabled,
}: {
  steps: PlanStep[];
  change: (steps: PlanStep[]) => void;
  disabled: boolean;
}) {
  const edit = (n: number, item: Partial<PlanStep>) => change(steps.map((s, i) => (i === n ? { ...s, ...item } : s)));
  return (
    <fieldset className={s.edit} disabled={disabled}>
      <legend>내 계획 편집</legend>
      {steps.map((step, i) => (
        <div className={s.row} key={i}>
          <textarea
            rows={2}
            value={step.text}
            aria-label={`${i + 1}번 단계`}
            onChange={(event) => edit(i, { text: event.target.value })}
          />
          <select
            aria-label={`${i + 1}번 진행 상태`}
            value={step.status}
            onChange={(event) => edit(i, { status: event.target.value as PlanProgress })}
          >
            {Object.entries(words).map(([key, word]) => (
              <option value={key} key={key}>
                {word}
              </option>
            ))}
          </select>
          <Button size="sm" aria-label={`${i + 1}번 단계 삭제`} onClick={() => change(steps.filter((_, n) => n !== i))}>
            삭제
          </Button>
        </div>
      ))}
      <Button
        size="sm"
        disabled={steps.length >= 64}
        onClick={() => change([...steps, { text: "", status: "pending" }])}
      >
        단계 추가
      </Button>
      {problem(steps) && <p role="status">{problem(steps)}</p>}
      {!steps.length && <p>빈 계획을 저장해도 이전 버전은 남습니다.</p>}
    </fieldset>
  );
}

// Align on the actual instruction. Repetition is meaningful and an inserted row
// must not turn every following status into somebody else's progress change.
export function differences(previous: PlanStep[], current: PlanStep[]) {
  const n = previous.length,
    m = current.length;
  const lengths = Array.from({ length: n + 1 }, () => new Uint8Array(m + 1));
  for (let i = n - 1; i >= 0; i--)
    for (let j = m - 1; j >= 0; j--) {
      lengths[i]![j] =
        previous[i]?.text === current[j]?.text
          ? lengths[i + 1]![j + 1]! + 1
          : Math.max(lengths[i + 1]![j]!, lengths[i]![j + 1]!);
    }
  const changes: string[] = [];
  let i = 0,
    j = 0;
  while (i < n || j < m) {
    const a = previous[i],
      b = current[j];
    if (a && b && a.text === b.text) {
      if (a.status !== b.status) changes.push(`${words[a.status]} → ${words[b.status]} · ${shown(a.text)}`);
      i++;
      j++;
    } else if (a && (!b || lengths[i + 1]![j]! >= lengths[i]![j + 1]!)) {
      changes.push(`삭제 · ${shown(a.text)}`);
      i++;
    } else if (b) {
      changes.push(`추가 · ${shown(b.text)}`);
      j++;
    }
  }
  return changes;
}

export function PlanChanges({ plan }: { plan: TaskPlan }) {
  const { id, source, version } = plan;
  const earlier = useRpcQuery("agents.plan", { id, source, version: version - 1 });
  if (earlier.error) return <p role="alert">이전 계획을 읽지 못했습니다.</p>;
  if (!earlier.data) return <p>이전 계획을 읽는 중…</p>;
  const changes = differences(earlier.data.plan.steps, plan.steps);
  return (
    <section aria-label="이전 버전과 차이">
      {changes.length ? (
        <ul>
          {changes.map((change, i) => (
            <li key={i}>{change}</li>
          ))}
        </ul>
      ) : (
        <p>내용과 상태가 같습니다.</p>
      )}
    </section>
  );
}
