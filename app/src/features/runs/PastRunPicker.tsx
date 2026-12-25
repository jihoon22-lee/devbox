import { useCallback, useId, useRef } from "react";
import type { Run } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import s from "./RunsPage.module.css";
import { liveRun, resultLabel } from "./runPresentation";
import { usePastRuns } from "./usePastRuns";

/**
 * The runs of one definition, newest first; hidden when there is only one.
 * The page keeps this mounted while a picked run loads, so the select keeps its focus.
 */
export function PastRunPicker({
  projectId,
  defId,
  value,
  shown,
  onPick,
}: {
  projectId: string;
  defId: string;
  /** The selected run, which may still be loading. */
  value: string;
  /** The run on screen once its detail has loaded. */
  shown?: Run;
  onPick: (runId: string) => void;
}) {
  const hint = useId();
  const past = usePastRuns({ kind: "project", id: projectId }, defId);
  const select = useRef<HTMLSelectElement>(null);
  // The last page takes [이전 실행 더 보기] away; a focus on it goes to the box, not to the page.
  // Stable, so that this runs only when the button's place is removed.
  const keepFocus = useCallback(
    (place: HTMLDivElement) => () => {
      if (place.contains(document.activeElement)) select.current?.focus();
    },
    [],
  );
  const runs = past.runs.map((item) => (shown?.id === item.id ? shown : item));
  // The shown run stays an option when it is older than what was read, so the value stays valid.
  if (shown && !runs.some((item) => item.id === shown.id)) {
    const at = runs.findIndex((item) => item.startedMs < shown.startedMs);
    runs.splice(at < 0 ? runs.length : at, 0, shown);
  }
  const failed = !!past.error && shown !== undefined;
  if (runs.length < 2 && !past.more && !failed) return null;
  return (
    <>
      {runs.length > 1 && (
        <label className={s.editorChoice}>
          지난 실행
          <select
            ref={select}
            aria-label="지난 실행"
            aria-describedby={hint}
            value={value}
            onChange={(event) => onPick(event.target.value)}
          >
            {runs.map((item) => (
              <option key={item.id} value={item.id}>
                {/* Runs started in the same second differ by their id. */}
                {`${new Date(item.startedMs).toLocaleString("ko-KR")} · ${item.id !== shown?.id && liveRun(item) && past.older.has(item.id) ? "마지막 확인 당시 " : ""}${resultLabel(item)} · ${item.id.slice(0, 8)}`}
              </option>
            ))}
          </select>
          <span id={hint}>최근 것부터 {past.runs.length}개</span>
        </label>
      )}
      {past.more && (
        <div ref={keepFocus} className={s.editorChoice}>
          <Button size="sm" aria-disabled={past.loading} onClick={past.loadMore}>
            이전 실행 더 보기
          </Button>
        </div>
      )}
      {failed && (
        <div role="alert" className={s.editorChoice}>
          지난 실행 목록을 불러오지 못했습니다.
          <Button size="sm" onClick={past.retry}>
            다시 불러오기
          </Button>
        </div>
      )}
    </>
  );
}
