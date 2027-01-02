import { useLayoutEffect, useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { composing } from "../../../workbench/input";
import { shown } from "../chat/unseen";
import { useDeleted, wasDeleted } from "../history/deleted";
import { stateLabel } from "../model";
import { ChangeDetails } from "./ChangeDetails";
import s from "./Compare.module.css";
import { loadComparison, type Report } from "./model";
import { Results } from "./Results";

export function CompareDialog({ ids, close, onNavigate }: { ids: string[]; close(): void; onNavigate?(): void }) {
  const { client, state, generation } = useRpcSession();
  const { data, error } = useRpcQuery("agents.list", { includeClosedHours: 24 });
  const deleted = useDeleted();
  const [selected, choose] = useState(() =>
    Array.from(new Set(ids))
      .filter((id) => !wasDeleted(id))
      .slice(0, 4),
  );
  const [search, filter] = useState("");
  const [result, show] = useState<Report>();
  const [failed, report] = useState(false);
  const [loading, busy] = useState(false);
  const job = useRef<AbortController | undefined>(undefined);
  const missing = selected.some((id) => deleted.has(id));
  // biome-ignore lint/correctness/useExhaustiveDependencies: Invalidate the comparison across every disconnect and daemon restart.
  useLayoutEffect(() => {
    const cancel = () => {
      job.current?.abort();
      job.current = undefined;
    };
    cancel();
    if (missing) choose((s) => s.filter((id) => !wasDeleted(id)));
    busy(false);
    report(false);
    show(undefined);
    return cancel;
  }, [client, state, generation, missing]);
  const list = data?.items.filter((t) => !deleted.has(t.id)) ?? [];
  const query = search.trim().toLowerCase();
  const visible = list.filter(
    (t) =>
      selected.includes(t.id) || [t.id, t.title, t.profile, t.projectId].some((v) => v?.toLowerCase().includes(query)),
  );
  const disabled = state !== "ready" || missing || selected.length === 0;
  function toggle(id: string) {
    job.current?.abort();
    job.current = undefined;
    choose((prev) => (prev.includes(id) ? prev.filter((v) => v !== id) : prev.length >= 4 ? prev : [...prev, id]));
    show(undefined);
    report(false);
    busy(false);
  }
  async function load() {
    if (job.current || disabled || client.state !== "ready" || composing()) return;
    const request = new AbortController();
    const welcome = client.welcomeCount;
    job.current = request;
    busy(true);
    show(undefined);
    report(false);
    try {
      const data = await loadComparison(client, selected, request.signal);
      if (
        !request.signal.aborted &&
        client.state === "ready" &&
        client.welcomeCount === welcome &&
        !selected.some(wasDeleted)
      )
        show(data);
    } catch {
      if (!request.signal.aborted) report(true);
    } finally {
      if (job.current === request) {
        busy(false);
        job.current = undefined;
      }
    }
  }
  return (
    <Dialog
      open
      title="작업 결과 비교"
      width={1140}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <>
          <Button onClick={close}>닫기</Button>
          {loading && (
            <Button
              onClick={() => {
                job.current?.abort();
                job.current = undefined;
                busy(false);
              }}
            >
              조회 취소
            </Button>
          )}
          <Button variant="primary" disabled={disabled || loading} onClick={() => void load()}>
            선택한 작업 비교
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <label className={s.line}>
          작업 찾기
          <input
            type="search"
            value={search}
            onChange={(e) => filter(e.target.value)}
            placeholder="제목, 작업 번호, 도구"
          />
          <span>선택 {selected.length} / 4</span>
        </label>
        <small>
          진행 중이거나 최근 24시간 안에 닫은 작업에서 고르세요. 한 개만 선택해도 심볼 분석과 기여 기록을 열 수
          있습니다.
        </small>
        <div className={s.choices}>
          {visible.map((t) => (
            <label className={s.choice} key={t.id}>
              <input
                type="checkbox"
                checked={selected.includes(t.id)}
                disabled={!selected.includes(t.id) && selected.length >= 4}
                onChange={() => toggle(t.id)}
              />
              <span>
                {shown(t.title)}
                <small>
                  {shown(t.id)} · {shown(t.profile)} · {stateLabel(t.state)}
                </small>
              </span>
            </label>
          ))}
          {selected
            .filter((id) => !list.some((t) => t.id === id) && !deleted.has(id))
            .map((id) => (
              <label className={s.choice} key={id}>
                <input type="checkbox" checked onChange={() => toggle(id)} />
                {shown(id)} · 현재 목록 밖의 작업
              </label>
            ))}
        </div>
        {error && <p role="alert">작업 목록을 새로 읽지 못했습니다.</p>}
        {state !== "ready" ? (
          <p role="status">연결한 뒤 다시 비교하세요.</p>
        ) : loading ? (
          <p role="status">변경 구간과 검사 근거를 읽고 있습니다…</p>
        ) : failed ? (
          <p role="alert">결과를 읽지 못했습니다. 선택한 작업을 확인하고 다시 시도하세요.</p>
        ) : null}
        {!disabled && result && (
          <>
            <Results
              report={result}
              close={() => {
                close();
                onNavigate?.();
              }}
            />
            <ChangeDetails report={result} />
          </>
        )}
      </div>
    </Dialog>
  );
}
