import { useState } from "react";
import type { AgentConnection, SaveConnection } from "../../rpc/gen/rpc";
import { useTopicInvalidation } from "../../rpc/query";
import { EditorDialog } from "../../shell/editorQuit";
import { mainWindow } from "../../shell/mainWindow";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { ConnectionEditor } from "./ConnectionEditor";
import { ConnectionPage } from "./ConnectionPage";
import s from "./Connections.module.css";
import { problem, protocol, rights, show } from "./model";
import { type Compose, SendPanel } from "./SendPanel";
import { options, useAction, useLocal } from "./useConnections";

export function ConnectionsDialog({ origin, close }: { origin: string | null; close: () => void }) {
  const action = useAction();
  const { client, act, busy, refresh, online, say } = action;
  const [after, page] = useState<string | null>(null);
  const [selected, select] = useState("");
  const [focus, setFocus] = useState("");
  const [compose, writing] = useState<{ form: Compose; c: AgentConnection }>();
  const [discard, ask] = useState<"dialog" | "editor">();
  const [editor, edit] = useState<AgentConnection | null>();
  const [modified, mark] = useState(false);
  const list = useLocal("connections.list", { after });
  // A failed refresh retains the previous result in the query cache. Its
  // addresses must stay hidden even when the user discards the open form.
  const verified = list.isError ? undefined : list.data;
  const items = verified?.items ?? [];
  const next = verified?.next;
  const active = items.find((c) => c.id === selected);
  useTopicInvalidation("connections.changed", [["connections.list"]], (payload) => payload.task === null);
  useTopicInvalidation("connections.changed", [["connections.history"], ["connections.task"]], { paced: true });
  const disabled = !mainWindow() || !online || list.isFetching || !verified || busy;
  function back() {
    edit(undefined);
    select("");
    setFocus("");
    writing(undefined);
  }
  function dismiss(target: "dialog" | "editor") {
    ask(undefined);
    writing(undefined);
    edit(undefined);
    mark(false);
    if (target === "dialog") close();
  }
  function leave(target: "dialog" | "editor") {
    if (action.locked() || composing()) return;
    if (modified || compose?.form.kind === "new" || compose?.form.kind === "resume") ask(target);
    else dismiss(target);
  }
  async function save(p: SaveConnection) {
    if (
      disabled ||
      editor === undefined ||
      (editor ? active?.id !== p.id || active?.version !== p.expect || editor.version !== p.expect : p.expect !== 0)
    )
      return false;
    return act(
      () => client.call("connections.save", p, options(client)),
      (c) => {
        if (c.id !== p.id || c.version !== p.expect + 1) throw new Error("stale");
        page(null);
        select(c.id);
        refresh();
      },
    );
  }
  function open(c: AgentConnection) {
    say("");
    select(c.id);
  }
  return (
    <EditorDialog
      open
      width={850}
      title="외부 에이전트"
      onOpenChange={(open) => {
        if (!open) leave("dialog");
      }}
      footer={
        <Button disabled={busy} onClick={() => leave("dialog")}>
          닫기
        </Button>
      }
    >
      <div className={s.stack}>
        {origin && <p>Devbox 작업 {show(origin)} · 선택한 결과만 초안으로 가져올 수 있습니다.</p>}
        {action.error && <p role="status">{action.error}</p>}
        {busy && <p role="status">요청 확인 중…</p>}
        {!online && <p role="status">다시 연결해 최신 설정을 확인할 때까지 요청할 수 없습니다.</p>}
        {list.isError && (
          <div className={s.line}>
            <p role="alert">{problem(list.error)}</p>
            <Button onClick={refresh}>다시 읽기</Button>
          </div>
        )}
        {discard && (
          <Dialog
            open
            title="작성한 내용 버리기"
            onOpenChange={(open) => {
              if (!open) ask(undefined);
            }}
            footer={
              <>
                <Button onClick={() => ask(undefined)}>계속 작성</Button>
                <Button
                  variant="danger"
                  onClick={() => {
                    if (!composing() && !action.locked()) dismiss(discard);
                  }}
                >
                  내용 버리기
                </Button>
              </>
            }
          >
            <p>이 창에서 작성한 내용은 닫으면 사라집니다. 이미 접수된 외부 작업은 계속됩니다.</p>
          </Dialog>
        )}
        {compose ? (
          <SendPanel
            compose={compose.form}
            origin={origin}
            action={action}
            c={compose.c}
            current={active}
            blocked={disabled || !!discard}
            close={() => leave("editor")}
            done={(key) => {
              writing(undefined);
              setFocus(key);
              refresh();
            }}
          />
        ) : editor !== undefined ? (
          <ConnectionEditor
            current={editor ? (active ?? editor) : null}
            unverified={!!editor && !active}
            disabled={disabled || !!discard || (!!editor && editor.version !== active?.version)}
            onSave={save}
            onModified={mark}
            onClose={(saved) => (saved ? dismiss("editor") : leave("editor"))}
          />
        ) : active ? (
          <ConnectionPage
            key={active.id + "-" + active.version}
            c={active}
            write={(form, task) => {
              setFocus(task);
              writing({ c: active, form });
            }}
            initial={focus}
            edit={() => edit(active)}
            back={back}
            origin={origin}
            action={action}
            disabled={disabled}
          />
        ) : selected ? (
          <div className={s.line}>
            <p role="status">{list.isFetching ? "연결 확인 중…" : "이 연결을 목록에서 찾을 수 없습니다."}</p>
            <Button onClick={back}>연결 목록</Button>
          </div>
        ) : (
          <>
            <div className={s.line}>
              <Button
                variant="primary"
                disabled={disabled}
                onClick={() => {
                  say("");
                  edit(null);
                }}
              >
                연결 등록
              </Button>
              <Button disabled={!online || busy || list.isFetching} onClick={refresh}>
                목록 새로고침
              </Button>
            </div>
            <p>
              등록한 로컬 주소 또는 외부 HTTPS 서버에만 연결합니다. 연결을 선택하기 전에는 원격 서버를 조회하지
              않습니다.
            </p>
            {list.isLoading && <p role="status">설정 읽는 중…</p>}
            {verified && !items.length && <p>등록한 연결이 없습니다.</p>}
            <div className={s.grid}>
              {items.map((c) => (
                <section key={c.id} className={s.card}>
                  <h2>{show(c.config.name)}</h2>
                  <p>
                    {protocol[c.config.protocol]} ·{" "}
                    {c.archived
                      ? "보관된 기록"
                      : !c.info
                        ? "연결 확인 필요"
                        : rights(c).send
                          ? "전송 가능"
                          : "조회 전용"}
                  </p>
                  {c.config.endpoint && <p className={s.hint}>{show(c.config.endpoint)}</p>}
                  <Button aria-label={show(c.config.name) + " 열기"} disabled={disabled} onClick={() => open(c)}>
                    열기
                  </Button>
                </section>
              ))}
            </div>
            <div className={s.line}>
              {after && (
                <Button disabled={disabled} onClick={() => page(null)}>
                  등록된 연결로 돌아가기
                </Button>
              )}
              {next && (
                <Button disabled={disabled} onClick={() => page(next)}>
                  보관된 기록 더 보기
                </Button>
              )}
            </div>
          </>
        )}
      </div>
    </EditorDialog>
  );
}
