import { useState } from "react";
import { connectionMessage } from "../../rpc/connectionMessages";
import type { AgentConnection, ExternalHeader, ExternalTask } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { Collect } from "./Collect";
import s from "./Connections.module.css";
import { ExternalResult } from "./ExternalResult";
import { operation, problem, rights, show, status, when } from "./model";
import type { Compose } from "./SendPanel";
import { type Action, useLocal } from "./useConnections";

type Choose = (id: string) => void;
export function History({
  c,
  origin,
  choose,
  action,
  compose,
}: {
  c: AgentConnection;
  origin: string | null;
  choose: Choose;
  action: Action;
  compose: (value: Compose) => void;
}) {
  const [before, page] = useState<string | null>(null);
  const history = useLocal("connections.history", { id: c.id, origin, before });
  const rows = history.data?.items ?? [];
  const blocked = action.busy || history.isFetching;
  return (
    <section className={s.stack} aria-label="저장한 기록">
      <div className={s.line}>
        <h2>{origin ? "이 작업의 외부 요청" : "저장한 기록"}</h2>
        <Button size="sm" disabled={blocked || !action.online} onClick={() => void history.refetch()}>
          기록 새로고침
        </Button>
      </div>
      {history.isLoading && <span role="status">기록 읽는 중…</span>}
      {history.isError ? (
        <p role="alert">{problem(history.error)}</p>
      ) : (
        history.data && !rows.length && <p>저장한 기록이 없습니다.</p>
      )}
      {rows.map((h) => (
        <div className={s.card} key={h.id}>
          <div className={s.line}>
            <strong>
              {operation[h.operation]} · {status(h)}
            </strong>
            <span>{when(h.updatedMs)}</span>
            <Button size="sm" disabled={action.busy} aria-label={"기록 열기 " + h.id} onClick={() => choose(h.id)}>
              기록 열기
            </Button>
            {rights(c, h).stop && (
              <Button
                size="sm"
                disabled={blocked || !action.online}
                onClick={() => compose({ kind: "cancel", previous: { header: h } })}
              >
                수신 중단
              </Button>
            )}
          </div>
          <p className={s.hint}>
            {h.remoteId ? "원격 작업 " + show(h.remoteId) : "요청 " + h.id} · 설정 {h.version}
          </p>
        </div>
      ))}
      <div className={s.line}>
        {before && (
          <Button disabled={blocked} onClick={() => page(null)}>
            최근 기록
          </Button>
        )}
        {rows.length > 0 && history.data?.more && (
          <Button disabled={blocked} onClick={() => page(rows.at(-1)?.id ?? null)}>
            이전 기록
          </Button>
        )}
      </div>
    </section>
  );
}

function Receipt({ h, choose, action }: { h: ExternalHeader; choose: Choose; action: Action }) {
  const previous = h.previous;
  return (
    <section className={s.card} aria-label="처리 상태">
      <h2>
        {operation[h.operation]} · {status(h)}
      </h2>
      <p className={s.hint}>
        요청 {h.id} · 설정 {h.version} · {when(h.startedMs)} → {when(h.updatedMs)}
      </p>
      {h.origin && <p>연결한 Devbox 작업 {show(h.origin)}</p>}
      {h.delivery === "unconfirmed" && (
        <p role="alert">
          서버의 처리 여부를 확인하지 못했습니다.{" "}
          {h.remoteId ? "원격 작업을 먼저 조회하세요." : "다시 보내기 전에 외부 서버의 기록을 확인하세요."}
        </p>
      )}
      {h.delivery === "stopped" && <p>이 PC에서 수신을 중단했습니다. 서버에서 작업이 계속될 수 있습니다.</p>}
      {h.fault && <p>{connectionMessage({ reason: h.fault }).title}</p>}
      {previous && (
        <Button size="sm" disabled={action.busy} onClick={() => choose(previous)}>
          앞선 요청 보기
        </Button>
      )}
    </section>
  );
}

interface Props {
  c: AgentConnection;
  id: string;
  choose: Choose;
  action: Action;
  origin: string | null;
  compose: (value: Compose) => void;
  refresh: (id: string, previous: string) => void;
  disabled: boolean;
}
export function LocalRecord({ c, id, choose, action, origin, compose, refresh, disabled }: Props) {
  const detail = useLocal("connections.task", { connection: c.id, task: id });
  const row = detail.data;
  const [collection, collect] = useState<{ task: ExternalTask; text: string }>();
  const back = () => choose("");
  if (!row || row.header.connection !== c.id || row.header.id !== id || detail.isError)
    return (
      <div className={s.card}>
        <p role="status">
          {detail.isFetching ? "기록 확인 중…" : "저장한 내용을 확인하지 못했습니다. 비밀 저장소와 목록을 확인하세요."}
        </p>
        <div className={s.line}>
          <Button onClick={back}>기록 목록</Button>
          <Button disabled={disabled || detail.isFetching} onClick={() => void detail.refetch()}>
            다시 확인
          </Button>
        </div>
      </div>
    );
  const h = row.header;
  const permit = rights(c, h);
  const blocked = disabled || detail.isFetching;
  const remoteId = h.remoteId;
  const cancel = () => compose({ kind: "cancel", previous: row });
  return (
    <div className={s.stack}>
      <div className={s.line}>
        <Button disabled={action.busy} onClick={back}>
          기록 목록
        </Button>
        {remoteId && permit.refresh && (
          <Button disabled={blocked} onClick={() => refresh(remoteId, id)}>
            원격 상태 다시 조회
          </Button>
        )}
        {permit.resume && (
          <Button disabled={blocked} onClick={() => compose({ kind: "resume", previous: row })}>
            이어서 답하기
          </Button>
        )}
        {permit.cancel && (
          <Button disabled={blocked} onClick={cancel}>
            원격 취소
          </Button>
        )}
        {permit.stop && (
          <Button disabled={disabled} onClick={cancel}>
            수신 중단
          </Button>
        )}
      </div>
      <Receipt h={h} choose={choose} action={action} />
      {(c.archived || h.version !== c.version) && <p>이전 설정의 기록입니다. 이 기록에서 외부로 보낼 수 없습니다.</p>}
      {collection && JSON.stringify(collection.task) === JSON.stringify(row) ? (
        <Collect source={row} action={action} origin={origin} text={collection.text} close={() => collect(undefined)} />
      ) : (
        <ExternalResult task={row} collect={(text) => collect({ task: row, text })} />
      )}
    </div>
  );
}
