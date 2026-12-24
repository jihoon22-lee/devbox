import { useId } from "react";
import type { Run } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import s from "./RunsPage.module.css";
import { resultLabel } from "./runPresentation";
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
  const runs = [...past.runs];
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
            aria-label="지난 실행"
            aria-describedby={hint}
            value={value}
            onChange={(event) => onPick(event.target.value)}
          >
            {runs.map((item) => (
              <option key={item.id} value={item.id}>
                {/* Runs started in the same second differ by their id. */}
                {`${new Date(item.startedMs).toLocaleString("ko-KR")} · ${resultLabel(item)} · ${item.id.slice(0, 8)}`}
              </option>
            ))}
          </select>
          <span id={hint}>최근 것부터 {runs.length}개</span>
        </label>
      )}
      {past.more && (
        <div className={s.editorChoice}>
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
