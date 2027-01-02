import { useState } from "react";
import type { AgentConnection, RemotePage } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { composing } from "../../workbench/input";
import s from "./Connections.module.css";
import { History, LocalRecord } from "./LocalRecord";
import { binding, protocol, rights, show, state, when } from "./model";
import type { Compose } from "./SendPanel";
import { type Action, options } from "./useConnections";

interface Props {
  c: AgentConnection;
  origin: string | null;
  action: Action;
  disabled: boolean;
  edit: () => void;
  write: (compose: Compose, focus: string) => void;
  initial: string;
  back: () => void;
}
interface RemoteProps {
  page?: RemotePage;
  blocked: boolean;
  list: (page: string | null) => void;
  fetchOne: (id: string) => void;
}
function Remote({ page, blocked, list, fetchOne }: RemoteProps) {
  const [id, setId] = useState("");
  const next = page?.next;
  return (
    <section className={s.card} aria-label="서버에서 조회">
      <div className={s.line}>
        <Button disabled={blocked} onClick={() => list(null)}>
          원격 작업 조회
        </Button>
        <label>
          원격 작업 ID
          <input disabled={blocked} value={id} onChange={(e) => setId(e.target.value)} />
        </label>
        <Button disabled={blocked || !id.trim()} onClick={() => fetchOne(id)}>
          ID로 가져오기
        </Button>
      </div>
      <p className={s.hint}>가져온 결과는 이 PC의 기록에 보관합니다. 외부 링크는 열지 않습니다.</p>
      {page && (
        <>
          {page.tasks.length === 0 && <p>이 페이지에 작업이 없습니다.</p>}
          {page.tasks.map((t) => (
            <div key={t.id} className={s.line}>
              <span>
                {show(t.label)} · {state[t.state]}
              </span>
              <Button size="sm" disabled={blocked} onClick={() => fetchOne(t.id)}>
                {show(t.id)} 가져오기
              </Button>
            </div>
          ))}
          {next && (
            <Button disabled={blocked} onClick={() => list(next)}>
              원격 작업 다음 쪽
            </Button>
          )}
        </>
      )}
    </section>
  );
}
function Info({ c }: { c: AgentConnection }) {
  const { config, info } = c;
  return (
    <div className={s.card}>
      <h2>
        {show(config.name)} · {protocol[config.protocol]}
      </h2>
      {c.archived ? (
        <p>연결을 삭제했습니다. 저장한 기록만 볼 수 있습니다.</p>
      ) : !config.endpoint ? (
        <p role="alert">비밀 보관 상태를 확인한 다음 다시 읽으세요.</p>
      ) : (
        <>
          <p>
            요청 {show(config.endpoint)} · 인증 {config.secretRef ? show(config.secretRef) : "없음"}
          </p>
          {config.cardUrl && <p>에이전트 카드 {show(config.cardUrl)}</p>}
          {info ? (
            <>
              <p>
                {show(info.name)} · {binding[info.binding]} · {info.streaming ? "스트림 지원" : "일반 응답"}
              </p>
              <p>{show(info.description)}</p>
              {info.skills.length > 0 && <p>지원 기능 {info.skills.map(show).join(", ")}</p>}
              <p>
                {rights(c).send ? "전송 가능" : "조회 전용"} ·{" "}
                {config.write && info.canCancel ? "원격 취소 지원" : "원격 취소 미지원"}
                {c.checkedMs !== null && " · 마지막 확인 " + when(c.checkedMs)}
              </p>
            </>
          ) : (
            <p>연결을 확인하면 지원 기능을 볼 수 있습니다. 메시지는 전송되지 않습니다.</p>
          )}
        </>
      )}
    </div>
  );
}
export function ConnectionPage({ c, origin, action, disabled, edit, back, write: begin, initial }: Props) {
  const { client, busy, act, refresh, say } = action;
  const [removing, remove] = useState(false);
  const [page, list] = useState<RemotePage>();
  const [task, select] = useState(initial);
  const write = (compose: Compose) => {
    if (!disabled && !composing()) begin(compose, task);
  };
  const target = { id: c.id, version: c.version };
  const permitted = rights(c);
  function choose(id: string) {
    if (!composing()) {
      select(id);
    }
  }
  function saved(key: string) {
    choose(key);
    refresh();
  }
  function fetchOne(remoteId: string, previous: string | null = null) {
    if (disabled || !permitted.lookup) return;
    void act(
      () => client.call("connections.fetch", { ...target, remoteId, previous }, options(client)),
      (result) => {
        if (
          result.header.connection !== c.id ||
          result.header.version !== c.version ||
          result.header.remoteId !== remoteId
        )
          throw new Error("changed");
        saved(result.header.id);
      },
    );
  }
  function probe() {
    if (disabled) return;
    void act(
      () => client.call("connections.probe", target, options(client)),
      () => {
        list(undefined);
        refresh();
      },
    );
  }
  function archive() {
    if (disabled) return;
    void act(
      () => client.call("connections.remove", target, options(client)),
      () => {
        back();
        refresh();
      },
    );
  }
  return (
    <div className={s.stack}>
      <Info c={c} />
      {removing ? (
        <div className={s.card}>
          <p>이 연결의 주소와 인증 참조를 삭제합니다. 비밀 값, 외부 작업과 이 PC에 저장한 기록은 유지합니다.</p>
          <div className={s.line}>
            <Button disabled={disabled} variant="danger" onClick={archive}>
              연결 삭제 확정
            </Button>
            <Button disabled={busy} onClick={() => remove(false)}>
              취소
            </Button>
          </div>
        </div>
      ) : (
        <>
          <div className={s.line}>
            {!c.archived && (
              <>
                <Button disabled={disabled || !c.config.endpoint} onClick={probe}>
                  연결 확인
                </Button>
                <Button disabled={disabled || !c.config.endpoint} onClick={edit}>
                  연결 편집
                </Button>
                <Button disabled={disabled} onClick={() => remove(true)}>
                  연결 삭제
                </Button>
              </>
            )}
            {permitted.send && (
              <Button variant="primary" disabled={disabled} onClick={() => write({ kind: "new", previous: null })}>
                새 메시지
              </Button>
            )}
          </div>
          {task ? (
            <LocalRecord
              key={task}
              c={c}
              origin={origin}
              id={task}
              choose={choose}
              action={action}
              compose={write}
              refresh={fetchOne}
              disabled={disabled}
            />
          ) : (
            <>
              {permitted.lookup && (
                <Remote
                  blocked={disabled}
                  page={page}
                  fetchOne={fetchOne}
                  list={(page) => {
                    void act(() => client.call("connections.remote", { ...target, page }), list);
                  }}
                />
              )}
              {origin && (
                <p className={s.hint}>
                  여기에 연결해 보낸 요청만 표시합니다. 원격에서 가져온 작업은 전체 기록에서 확인할 수 있습니다.
                </p>
              )}
              <History c={c} origin={origin} choose={choose} action={action} compose={write} />
            </>
          )}
        </>
      )}
      <div className={s.line}>
        <Button
          disabled={busy}
          onClick={() => {
            say("");
            back();
          }}
        >
          연결 목록
        </Button>
      </div>
    </div>
  );
}
