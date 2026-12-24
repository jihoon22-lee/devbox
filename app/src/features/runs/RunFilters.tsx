import { Button } from "../../ui";
import s from "./RunsPage.module.css";
import { type RunFilter, useRunFilters } from "./runFilterStore";

/** `clearable` is false while the "nothing matches" line offers the same button. */
export function RunFilters({ clearable }: { clearable: boolean }) {
  const { text, state, kind, set, clear } = useRunFilters();
  return (
    <div className={s.filters}>
      <input
        type="search"
        aria-label="실행 찾기"
        placeholder="실행 찾기"
        value={text}
        onChange={(event) => set({ text: event.target.value })}
      />
      <select
        aria-label="상태"
        value={state}
        onChange={(event) => set({ state: event.target.value as RunFilter["state"] })}
      >
        <option value="">모든 상태</option>
        <option value="live">실행 중</option>
        <option value="failed">실패</option>
        <option value="other">그 밖</option>
      </select>
      <select
        aria-label="유형"
        value={kind}
        onChange={(event) => set({ kind: event.target.value as RunFilter["kind"] })}
      >
        <option value="">모든 유형</option>
        <option value="service">서비스</option>
        <option value="task">작업</option>
        <option value="schedule">예약</option>
        <option value="noDefinition">정의 없는 실행</option>
        <option value="container">컨테이너</option>
        <option value="unit">사용자 서비스</option>
      </select>
      {clearable && !!(text || state || kind) && (
        <Button size="sm" onClick={clear}>
          필터 지우기
        </Button>
      )}
    </div>
  );
}
