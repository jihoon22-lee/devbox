import { lazy, Suspense, useRef, useState } from "react";
import type { Workspace, WorkspaceAction, WorkspaceDelete, WorkspaceDraft } from "../../rpc/gen/rpc";
import { useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { beginEditorOperation, EditorDialog } from "../../shell/editorQuit";
import { mainWindow } from "../../shell/mainWindow";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { wasDeleted } from "../agents/history/deleted";
import { visibleTrustText as show } from "../projects/visibleTrustText";
import { problem } from "./model";
import { statusKey, useWorkspace } from "./useWorkspace";
import s from "./Workspace.module.css";
import { WorkspaceDetails } from "./WorkspaceDetails";
import { WorkspaceEditor } from "./WorkspaceEditor";

const CompareDialog = lazy(async () => ({ default: (await import("../agents/compare/CompareDialog")).CompareDialog }));

export function WorkspaceDialog({ close }: { close(): void }) {
  const { client, qc, generation } = useRpcSession();
  const [id, select] = useState("");
  const [editor, edit] = useState<Workspace | null>();
  const [comparison, compare] = useState<string[]>();
  const [cancel, ask] = useState(false);
  const [notice, say] = useState("");
  const writing = useRef(false);
  const { list, detail, value, header, stale, ready, online } = useWorkspace(id);
  const save = useRpcMutation("workspaces.save");
  const remove = useRpcMutation("workspaces.remove");
  const start = useRpcMutation("workspaces.prepare");
  const busy = save.isPending || remove.isPending || start.isPending;
  const changed =
    !!editor &&
    (!!(header && header.version > editor.version) ||
      detail.isError ||
      stale ||
      !!(value && value.workspace.version !== editor.version));
  const leave = () => {
    if (busy || writing.current || composing()) return;
    if (editor !== undefined) ask(true);
    else close();
  };
  const refresh = (key: string) => {
    void qc.invalidateQueries({ queryKey: ["workspaces.list"] });
    if (key) void qc.invalidateQueries({ queryKey: statusKey(key) });
  };
  const write = async <T,>(run: () => Promise<T>, success: (data: T) => void) => {
    if (writing.current || composing() || !mainWindow() || client.state !== "ready") return;
    const release = beginEditorOperation();
    if (!release) return;
    writing.current = true;
    const welcome = client.welcomeCount;
    say("");
    try {
      const result = await run();
      if (client.welcomeCount === welcome && client.state === "ready") success(result);
      else {
        say("연결이 바뀌었습니다. 공간과 작업 목록에서 처리 결과를 다시 확인하세요.");
        refresh(id);
      }
    } catch (error) {
      say(problem(error));
      refresh(id);
    } finally {
      release();
      writing.current = false;
    }
  };
  function saveDraft(draft: WorkspaceDraft) {
    if (changed || (editor && (!ready || draft.expect !== editor.version || draft.id !== editor.id))) return;
    void write(
      () => save.mutateAsync(draft),
      (saved) => {
        if (saved.id !== draft.id || saved.version <= draft.expect) {
          say("저장한 공간을 다시 확인하세요.");
          refresh(id);
          return;
        }
        edit(undefined);
        select(saved.id);
        refresh(saved.id);
      },
    );
  }
  function removeSpace(input: WorkspaceDelete) {
    if (!ready || input.id !== id || input.expect !== value?.workspace.version) return;
    void write(
      () => remove.mutateAsync(input),
      () => {
        select("");
        qc.removeQueries({ queryKey: statusKey(id) });
        refresh("");
      },
    );
  }
  function prepare(input: WorkspaceAction) {
    if (!ready || input.id !== id || input.expect !== value?.expect) return;
    void write(
      () => start.mutateAsync(input),
      (result) => {
        if (result.workspace.id === id) qc.setQueryData(statusKey(id), result);
        else say("준비 결과의 공간이 다릅니다. 다시 확인하세요.");
        refresh(id);
        void qc.invalidateQueries({ queryKey: ["agents.list"] });
      },
    );
  }
  return (
    <EditorDialog
      open
      title="공동 작업 공간"
      width={890}
      onOpenChange={(open) => {
        if (!open) leave();
      }}
      footer={
        <>
          {editor !== undefined ? (
            <Button disabled={busy} onClick={leave}>
              편집 취소
            </Button>
          ) : (
            <>
              {id && (
                <Button
                  disabled={busy}
                  onClick={() => {
                    select("");
                    say("");
                  }}
                >
                  공간 목록
                </Button>
              )}
              <Button disabled={busy} onClick={leave}>
                닫기
              </Button>
            </>
          )}
          <Button
            disabled={!online || busy}
            onClick={() => {
              say("");
              refresh(id);
              if (editor !== undefined) {
                for (const key of ["projects.list", "agents.profiles", "agents.list"])
                  void qc.invalidateQueries({ queryKey: [key] });
              }
            }}
          >
            다시 확인
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        {!online && <p role="alert">연결이 끊겼습니다. 연결 후 다시 확인하세요.</p>}
        {busy && <p role="status">{start.isPending ? "선택한 프로젝트를 준비하는 중…" : "변경을 저장하는 중…"}</p>}
        {notice && <p role="alert">{notice}</p>}
        {list.error && <p role="alert">{problem(list.error)}</p>}
        {id && detail.error && <p role="alert">{problem(detail.error)}</p>}
        {editor !== undefined ? (
          <WorkspaceEditor
            prior={editor}
            current={editor ? value : undefined}
            ready={editor ? ready : online}
            changed={changed}
            busy={busy}
            save={saveDraft}
          />
        ) : !id ? (
          <div className={s.stack}>
            <div className={s.line}>
              <p>관련 프로젝트의 계획과 역할을 정하고 작업을 한곳에서 확인하세요.</p>
              <Button
                variant="primary"
                disabled={!online || busy}
                onClick={() => {
                  say("");
                  edit(null);
                }}
              >
                새 공간
              </Button>
            </div>
            {list.isPending && online && <p role="status">공간 목록을 읽는 중…</p>}
            {list.data?.items.length === 0 && <p>저장한 공동 작업 공간이 없습니다.</p>}
            <div className={s.grid}>
              {list.data?.items.map((row) => (
                <div key={row.id} className={s.card}>
                  <h3>{show(row.name)}</h3>
                  <small>
                    프로젝트 {row.count}개 · 버전 {row.version} · {new Date(row.updatedMs).toLocaleString("ko-KR")}
                  </small>
                  <Button
                    disabled={!online || busy}
                    aria-label={show(row.name) + " 열기"}
                    onClick={() => {
                      say("");
                      select(row.id);
                    }}
                  >
                    열기
                  </Button>
                </div>
              ))}
            </div>
          </div>
        ) : !online ? null : stale ? (
          <p role="alert">공간이 바뀌었습니다. 목록과 상태를 다시 확인하세요.</p>
        ) : value && !detail.error ? (
          <WorkspaceDetails
            key={JSON.stringify([id, value.workspace.version, value.expect, client.welcomeCount, generation])}
            status={value}
            active={ready && !busy}
            edit={() => {
              say("");
              edit(value.workspace);
            }}
            remove={removeSpace}
            prepare={prepare}
            compare={(ids) => {
              if (ready && !busy && mainWindow() && !composing() && !ids.some(wasDeleted)) compare(ids);
            }}
            close={close}
          />
        ) : detail.isPending ? (
          <p role="status">프로젝트 상태와 기준을 읽는 중…</p>
        ) : null}
      </div>
      {comparison && (
        <Suspense fallback={<p role="status">비교 화면 여는 중…</p>}>
          <CompareDialog ids={comparison} close={() => compare(undefined)} onNavigate={close} />
        </Suspense>
      )}
      {cancel && (
        <Dialog
          open
          title="편집 취소"
          onOpenChange={(open) => {
            if (!open) ask(false);
          }}
          footer={
            <>
              <Button onClick={() => ask(false)}>계속 편집</Button>
              <Button
                variant="danger"
                onClick={() => {
                  edit(undefined);
                  ask(false);
                  say("");
                }}
              >
                입력 버리기
              </Button>
            </>
          }
        >
          <p>저장하지 않은 입력을 버리시겠어요? 기존 작업과 폴더는 그대로 남습니다.</p>
        </Dialog>
      )}
    </EditorDialog>
  );
}
