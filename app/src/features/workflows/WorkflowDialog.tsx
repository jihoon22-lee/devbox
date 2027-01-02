import { useState } from "react";
import type { WorkflowRun } from "../../rpc/gen/rpc";
import { EditorDialog, useEditorDraft } from "../../shell/editorQuit";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { AutomationDialog } from "./AutomationDialog";
import { problem, sameDefinition, show } from "./model";
import { Review } from "./Review";
import { useWorkflow } from "./useWorkflow";
import s from "./Workflow.module.css";
import { WorkflowEditor } from "./WorkflowEditor";
import { WorkflowListView } from "./WorkflowListView";
import { WorkflowProgressView } from "./WorkflowProgressView";

export function WorkflowDialog({ definition, close }: { definition?: string; close(): void }) {
  const w = useWorkflow(definition);
  const [discard, ask] = useState<"list" | "close">();
  // A daemon reset can unmount the progress view before its replacement
  // arrives. The editor keeps the originally selected run for a fresh review.
  const [automation, manage] = useState<WorkflowRun | "global">();
  const { screen, input, online, busy, list } = w;
  const unsaved = input && (input.copied || !sameDefinition(input.draft, input.base));
  useEditorDraft("워크플로", unsaved ? input?.draft : undefined);
  const leave = (target: "close" | "list") => {
    if (busy || w.pending() || composing()) return;
    if (w.modified) ask(target);
    else if (target === "list") w.back();
    else close();
  };
  const finish = () => {
    if (busy || w.pending() || composing()) return;
    ask(undefined);
    if (discard === "close") close();
    else w.back();
  };
  return (
    <EditorDialog
      open
      title="워크플로"
      width={940}
      onOpenChange={(open) => {
        if (!open) leave("close");
      }}
      footer={
        <>
          {screen.kind !== "list" && (
            <Button disabled={busy} onClick={() => leave("list")}>
              목록
            </Button>
          )}
          <Button disabled={busy || !online} onClick={w.refresh}>
            다시 확인
          </Button>
          <Button disabled={busy} onClick={() => leave("close")}>
            닫기
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        {!online && <p role="alert">연결이 끊겼습니다. 연결 후 다시 확인하세요.</p>}
        {busy && <p role="status">요청 처리 중…</p>}
        {w.notice && <p role="alert">{w.notice}</p>}
        {list.error && (
          <div className={s.line}>
            <p role="alert">{problem(list.error)}</p>
            {w.before && (
              <Button disabled={busy} onClick={() => w.page(null)}>
                최근 실행 보기
              </Button>
            )}
          </div>
        )}
        {w.sourceError && <p role="alert">{problem(w.sourceError)}</p>}
        {w.runError && <p role="alert">{problem(w.runError)}</p>}
        {screen.kind === "list" && (
          <>
            {list.isPending && online && <p role="status">목록 읽는 중…</p>}
            <WorkflowListView
              data={list.data}
              ready={w.listReady}
              before={w.before}
              page={w.page}
              create={w.create}
              edit={w.open}
              inspect={w.progress}
              manage={() => {
                if (!composing()) manage("global");
              }}
            />
          </>
        )}
        {screen.kind === "invalid" && (
          <p role="alert">워크플로 참조 형식이 올바르지 않습니다. 목록에서 다시 선택하세요.</p>
        )}
        {screen.kind === "load" &&
          !w.sourceError &&
          (w.mismatched ? (
            <p role="alert">요청한 워크플로와 읽은 버전이 다릅니다.</p>
          ) : (
            online && <p role="status">워크플로 읽는 중…</p>
          ))}
        {input && (
          <>
            {input.copied && (
              <small>사본의 원본 · {show(input.copied)} · 원본의 실행과 승인은 이어지지 않습니다.</small>
            )}
            <WorkflowEditor
              key={input.draft.id}
              value={input.draft}
              modified={w.modified}
              stale={w.stale}
              ready={w.canEdit}
              busy={busy}
              set={w.editing}
              copy={() => w.copy(input.draft)}
              review={w.review}
            />
            {w.prompt && (
              <Review value={input.draft} request={w.prompt} ready={w.canEdit} back={w.dismiss} accept={w.accept} />
            )}
          </>
        )}
        {screen.kind === "progress" && (
          <>
            {screen.lost && !w.run && (
              <p role="alert">
                시작 요청을 다시 보내지 않습니다. 요청 ID · {show(screen.id)}로 실행 기록을 확인하세요.
              </p>
            )}
            {w.runStale && <p role="alert">실행 상태가 바뀌었거나 단계에 필요한 정보가 없습니다. 다시 확인하세요.</p>}
            {w.run ? (
              <WorkflowProgressView
                key={screen.id}
                run={w.run}
                grant={w.grant}
                manage={manage}
                ready={w.canControl}
                reviewKey={
                  !online || w.runStale
                    ? null
                    : JSON.stringify([w.generation, w.welcome, w.run.change, w.grant?.id, w.grant?.version])
                }
                busy={busy}
                close={() => leave("close")}
                copy={() => w.copy(w.run!.definition)}
                submit={w.control}
              />
            ) : (
              !w.runStale && !w.runError && online && <p role="status">진행 상황 읽는 중…</p>
            )}
          </>
        )}
      </div>
      {automation && (
        <AutomationDialog run={automation === "global" ? undefined : automation} onClose={() => manage(undefined)} />
      )}
      {discard && (
        <Dialog
          open
          title="편집 취소"
          onOpenChange={(open) => {
            if (!open) ask(undefined);
          }}
          footer={
            <>
              <Button onClick={() => ask(undefined)}>계속 편집</Button>
              <Button variant="danger" onClick={finish}>
                입력 버리기
              </Button>
            </>
          }
        >
          <p>저장하지 않은 입력을 버리시겠어요? 저장한 버전과 진행 중인 실행은 그대로 남습니다.</p>
        </Dialog>
      )}
    </EditorDialog>
  );
}
