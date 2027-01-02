import { useState } from "react";
import type {
  AgentConnection,
  ConnectionIntent,
  ConnectionPreview,
  ExternalHeader,
  ExternalInput,
  ExternalInterrupt,
  ExternalTask,
} from "../../rpc/gen/rpc";
import { useEditorDraft } from "../../shell/editorQuit";
import { Button } from "../../ui";
import { visibleTrustNote } from "../projects/visibleTrustText";
import s from "./Connections.module.css";
import { operation, protocol, show } from "./model";
import { type Action, options } from "./useConnections";

interface Item {
  text: string;
  json: boolean;
  cancelled: boolean;
}
const empty: Item = { text: "", json: false, cancelled: false };

function Interrupt({ row, value, set }: { row: ExternalInterrupt; value: Item; set: (value: Item) => void }) {
  const name = show(row.id);
  return (
    <div className={s.card}>
      <strong>
        {name} · {show(row.reason)}
      </strong>
      {row.detail && <pre>{show(row.detail)}</pre>}
      {row.expiresAt && <p>응답 기한 {show(row.expiresAt)}</p>}
      <label>
        {name} 답변
        <textarea
          value={value.text}
          disabled={value.cancelled}
          onChange={(e) => set({ ...value, text: e.target.value })}
        />
      </label>
      <div className={s.line}>
        <label>
          <input
            type="checkbox"
            disabled={value.cancelled}
            checked={value.json}
            onChange={(e) => set({ ...value, json: e.target.checked })}
          />{" "}
          {name} JSON으로 응답
        </label>
        <label>
          <input
            type="checkbox"
            checked={value.cancelled}
            onChange={(e) => set({ ...value, cancelled: e.target.checked })}
          />{" "}
          {name} 답변 취소
        </label>
      </div>
    </div>
  );
}

function Confirm({ review, c }: { review: ConnectionPreview; c: AgentConnection }) {
  const body = review.intent.input;
  const stop = body === null && review.protocol === "agUi";
  return (
    <div className={s.card} aria-label="요청 최종 확인">
      <h3>
        {stop ? "이 PC에서 수신 중단" : operation[review.operation]} · {protocol[review.protocol]}
      </h3>
      <p>
        {show(c.config.name)} · 설정 {review.intent.version}
      </p>
      {stop ? (
        <p>외부 실행은 계속될 수 있습니다. 서버에 취소를 보내지 않습니다.</p>
      ) : (
        <>
          <p>{show(review.endpoint)}</p>
          <p>
            인증 {c.config.secretRef ? show(c.config.secretRef) : "없음"} · 가린 곳 {review.masked}개
          </p>
        </>
      )}
      {review.remoteId && <p>원격 작업 {show(review.remoteId)}</p>}
      {review.threadId && <p>외부 대화 {show(review.threadId)}</p>}
      {body ? (
        <>
          <p>{visibleTrustNote}</p>
          {body.message && <pre>{show(body.message)}</pre>}
          {body.answers.map((a) => (
            <div key={a.id}>
              <strong>
                {show(a.id)} · {a.cancelled ? "답변 취소" : "답변"}
              </strong>
              {a.payload !== null && <pre>{show(a.payload)}</pre>}
            </div>
          ))}
          <p>위 내용만 전송합니다. 원래 작업의 대화, 파일과 초안은 포함하지 않습니다.</p>
        </>
      ) : (
        !stop && <p>위 작업의 취소를 외부 서버에 요청합니다.</p>
      )}
    </div>
  );
}
export type Compose =
  | { kind: "new"; previous: null }
  | { kind: "resume"; previous: ExternalTask }
  | { kind: "cancel"; previous: { header: ExternalHeader; snapshot?: ExternalTask["snapshot"] } };
interface Props {
  c: AgentConnection;
  compose: Compose;
  current: AgentConnection | undefined;
  action: Action;
  origin: string | null;
  blocked: boolean;
  done: (key: string) => void;
  close: () => void;
}
export function SendPanel({ c, compose, origin, action, done, blocked, close, current }: Props) {
  const { client, busy, act } = action;
  const [text, setText] = useState("");
  const [items, set] = useState(() => new Map<string, Item>());
  const [prepared, review] = useState<{ data: ConnectionPreview; welcome: number; signature: string }>();
  const signature = JSON.stringify(c);
  const [uncertain, hold] = useState<string>();
  const { previous, kind } = compose;
  const cancel = kind === "cancel";
  const resume = kind === "resume" && c.config.protocol === "agUi";
  const stop = cancel && c.config.protocol === "agUi";
  const answers = [...items.values()].some((item) => item.text || item.json || item.cancelled);
  useEditorDraft("외부 에이전트 메시지", cancel ? undefined : resume ? (answers ? items : undefined) : text);
  const prompts = previous?.snapshot?.interrupts ?? [];
  const incomplete = resume
    ? !prompts.length ||
      prompts.some((p) => {
        const v = items.get(p.id);
        return !v || (!v.cancelled && !v.text.trim());
      })
    : !cancel && !text.trim();
  const stale = stop ? current?.id !== c.id || current.version !== c.version : signature !== JSON.stringify(current);
  const disabled = busy || blocked || !action.online || stale || !!uncertain;
  const valid = !stale && prepared && prepared.signature === signature && prepared.welcome === client.welcomeCount;
  const prepare = () => {
    if (disabled || incomplete) return;
    const input: ExternalInput | null = cancel
      ? null
      : resume
        ? {
            message: "",
            answers: prompts.map(({ id }) => {
              const item = items.get(id) ?? empty;
              return {
                id,
                cancelled: item.cancelled,
                payload: item.cancelled ? null : item.json ? item.text : JSON.stringify(item.text),
              };
            }),
          }
        : { message: text, answers: [] };
    const request: ConnectionIntent = {
      connection: c.id,
      version: c.version,
      origin: previous ? previous.header.origin : origin,
      previous: previous?.header.id ?? null,
      previousUpdate: stop ? null : (previous?.header.update ?? null),
      nonce: crypto.randomUUID(),
      input,
    };
    const welcome = client.welcomeCount;
    void act(
      () => client.call("connections.preview", request),
      (data) => {
        const accepted = data.intent;
        if (
          data.protocol !== c.config.protocol ||
          data.endpoint !== (stop ? "" : c.config.endpoint) ||
          accepted.connection !== c.id ||
          accepted.version !== c.version ||
          accepted.previous !== request.previous ||
          accepted.previousUpdate !== request.previousUpdate ||
          accepted.origin !== request.origin ||
          accepted.nonce !== request.nonce ||
          (accepted.input === null) !== cancel ||
          data.operation !== (cancel ? "cancel" : previous ? "resume" : "send")
        )
          throw new Error("mismatch");
        review({ data, welcome, signature });
      },
    );
  };
  const commit = () => {
    if (disabled || !prepared || !valid) return;
    const { intent, expect } = prepared.data;
    const key = stop && intent.previous ? intent.previous : intent.nonce;
    // A lost acknowledgement is resolved exclusively by reading the persisted record.
    // No transport retry or second action with a new ID on this review.
    void act(
      () => client.call(cancel ? "connections.cancel" : "connections.send", { intent, expect }, options(client)),
      (response) => {
        if (response.header.connection !== c.id || response.header.id !== key) {
          action.say("접수한 대상을 확인할 수 없습니다. 기록을 확인하세요.");
          hold(key);
          return;
        }
        done(key);
      },
      () => hold(key),
    );
  };
  return (
    <section className={s.card} aria-label="외부 요청 작성">
      <h2>{kind === "new" ? "새 메시지" : cancel ? (stop ? "수신 중단" : "원격 취소") : "이어서 답하기"}</h2>
      {stale && <p role="alert">작성 당시의 연결과 다릅니다. 이 입력을 다른 서버에 전달할 수 없습니다.</p>}
      {uncertain && prepared ? (
        <ReceiptLookup request={uncertain} data={prepared.data} action={action} done={done} />
      ) : prepared ? (
        valid ? (
          <>
            {previous && (
              <p>
                앞선 요청 {previous.header.id} · {new Date(previous.header.startedMs).toLocaleString("ko-KR")}
              </p>
            )}
            {previous?.snapshot?.statusId && <p>현재 질문 {show(previous.snapshot.statusId)}</p>}
            {previous?.snapshot && kind === "resume" && (
              <pre>
                {show(
                  previous.snapshot.events.findLast(
                    (e) => e.kind === "answer" && (!previous.snapshot?.statusId || e.id === previous.snapshot.statusId),
                  )?.text ?? "",
                )}
              </pre>
            )}
            <Confirm c={c} review={prepared.data} />
            <div className={s.line}>
              <Button variant={cancel ? "danger" : "primary"} disabled={disabled} onClick={commit}>
                {cancel ? (stop ? "수신 중단 확정" : "원격 취소 확정") : "한 번 전송"}
              </Button>
              <Button disabled={busy} onClick={() => review(undefined)}>
                확인 취소
              </Button>
            </div>
          </>
        ) : (
          <>
            <p role="alert">연결이 달라졌습니다. 전송할 내용을 다시 확인하세요.</p>
            <Button disabled={busy} onClick={() => review(undefined)}>
              작성으로 돌아가기
            </Button>
          </>
        )
      ) : (
        <>
          {!cancel &&
            (resume ? (
              <>
                <p>앞선 실행은 끝났습니다. 모든 요청에 답하면 같은 대화에서 새 실행을 시작합니다.</p>
                <fieldset className={s.stack} disabled={busy || stale}>
                  {prompts.map((p) => (
                    <Interrupt
                      key={p.id}
                      row={p}
                      value={items.get(p.id) ?? empty}
                      set={(v) => set(new Map(items).set(p.id, v))}
                    />
                  ))}
                </fieldset>
              </>
            ) : (
              <label>
                보낼 메시지
                <textarea
                  rows={5}
                  readOnly={stale}
                  disabled={busy}
                  value={text}
                  onChange={(e) => setText(e.target.value)}
                />
              </label>
            ))}
          <p className={s.hint}>
            {cancel
              ? stop
                ? "이 PC에서만 수신을 중단합니다."
                : "원격 작업의 실제 상태를 다시 확인합니다."
              : "외부로 보낼 입력만 작성하세요. 비밀 값은 입력하지 마세요. 입력 한도는 64 KiB입니다."}
          </p>
          <div className={s.line}>
            <Button disabled={disabled || incomplete} onClick={prepare}>
              {cancel ? "대상 확인" : "전송 내용 확인"}
            </Button>
          </div>
        </>
      )}
      <Button disabled={busy} onClick={close}>
        {cancel ? "작업으로 돌아가기" : "작성 취소"}
      </Button>
    </section>
  );
}

function ReceiptLookup({
  data,
  request,
  action,
  done,
}: {
  data: ConnectionPreview;
  request: string;
  action: Action;
  done: (key: string) => void;
}) {
  const { client, act, online, busy } = action;
  const [notice, say] = useState("");
  function lookup() {
    void act(async () => {
      const row = await client.call("connections.task", { connection: data.intent.connection, task: request });
      if (row.header.id !== request || row.header.connection !== data.intent.connection) throw new Error("changed");
      return row.header.id;
    }, done);
  }
  const input = data.intent.input;
  return (
    <div className={s.card}>
      <p role="alert">결과 확인 필요 · 요청 {request}</p>
      <p>같은 내용을 다시 보내지 않습니다. 이 창에서만 확인한 입력을 보관합니다.</p>
      {input && (
        <details>
          <summary>전송을 확인한 입력</summary>
          <pre>{show(input.message || JSON.stringify(input.answers))}</pre>
        </details>
      )}
      <Button
        disabled={!online || busy}
        onClick={() => {
          say("저장된 결과만 조회합니다.");
          lookup();
        }}
      >
        접수 기록 확인
      </Button>
      {notice && <span role="status">{notice}</span>}
    </div>
  );
}
