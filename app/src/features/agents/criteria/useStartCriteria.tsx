import { useState } from "react";
import { useRpcMutation } from "../../../rpc/query";
import { Button, Dialog, useToasts } from "../../../ui";
import { wasDeleted } from "../chat/parts/parts";
import { continueInDraft } from "../detail/drafts";
import type { StartDraft } from "../start/startDraft";
import { forNewTask } from "./model";

/** The task already exists. Retry only the version-zero write, never the start itself. */
export function useStartCriteria(onStarted: (id: string) => void, clearSent: (sent: StartDraft) => void) {
  const save = useRpcMutation("agents.set_criteria");
  const link = useRpcMutation("agents.link_task");
  const [pendingLink, setPendingLink] = useState<{ id: string; sent: StartDraft }>();
  const [failed, setFailed] = useState<{ id: string; sent: StartDraft }>();
  const [other, setOther] = useState<{ id: string; sent: StartDraft }>();
  const [joining, setJoining] = useState(false);
  const done = (id: string, sent: StartDraft) => {
    clearSent(sent);
    onStarted(id);
  };
  const saveCriteria = async (id: string, sent: StartDraft) => {
    const items = forNewTask(sent.criteria);
    if (items?.length) {
      try {
        await save.mutateAsync({ id, version: 0, items });
      } catch {
        setFailed({ id, sent });
        return;
      }
    }
    done(id, sent);
  };
  const complete = async (id: string, sent: StartDraft) => {
    const context = sent.context;
    if (context?.origin && context.kind !== "new" && !wasDeleted(context.origin)) {
      try {
        await link.mutateAsync({ id, origin: context.origin, kind: context.kind });
      } catch {
        setPendingLink({ id, sent });
        return;
      }
    }
    setPendingLink(undefined);
    await saveCriteria(id, sent);
  };
  const movePrompt = async (id: string, sent: StartDraft) => {
    if (joining || wasDeleted(id)) return;
    setJoining(true);
    try {
      if (sent.prompt && !(await continueInDraft(id, sent.prompt))) {
        useToasts.getState().push({
          tone: "danger",
          title: "다른 창의 작업에 지시문을 저장하지 못했습니다.",
          body: "이 창에 지시문을 보관했습니다. 입력 중인 글과 저장 공간을 확인하세요.",
        });
        return;
      }
      if (wasDeleted(id)) return;
      useToasts.getState().push({ tone: "info", title: "다른 창에서 먼저 이어서 하고 있어 그 작업을 열었습니다." });
      done(id, sent);
    } finally {
      setJoining(false);
    }
  };
  // Another window started its own task. Neither its conditions nor this draft are ours to replace.
  const held = async (id: string, sent: StartDraft) => {
    if (wasDeleted(id)) return;
    if (sent.criteria?.length) setOther({ id, sent });
    else await movePrompt(id, sent);
  };
  const problem = pendingLink ? (
    <Dialog
      open
      title="작업은 시작했습니다"
      onOpenChange={() => {}}
      footer={
        <>
          <Button
            disabled={link.isPending}
            onClick={() => {
              setPendingLink(undefined);
              void saveCriteria(pendingLink.id, pendingLink.sent);
            }}
          >
            연결 없이 계속
          </Button>
          <Button disabled={link.isPending} onClick={() => void complete(pendingLink.id, pendingLink.sent)}>
            연결만 다시 저장
          </Button>
        </>
      }
    >
      <p role="alert">원래 작업과의 연결을 확인하지 못했습니다. 연결을 다시 저장해도 작업을 새로 시작하지 않습니다.</p>
    </Dialog>
  ) : other ? (
    <Dialog
      open
      title="다른 창에서 먼저 이어서 하고 있습니다"
      onOpenChange={(open) => {
        if (!open && !joining) setOther(undefined);
      }}
      footer={
        <>
          <Button disabled={joining} onClick={() => setOther(undefined)}>
            돌아가기
          </Button>
          <Button disabled={joining} onClick={() => void movePrompt(other.id, other.sent)}>
            조건 빼고 작업 열기
          </Button>
          <Button
            variant="primary"
            disabled={joining}
            onClick={() => {
              if (!wasDeleted(other.id)) onStarted(other.id);
            }}
          >
            초안 유지하고 작업 열기
          </Button>
        </>
      }
    >
      <p>
        초안을 유지하면 지시문과 완료 조건을 이 창에 남깁니다. 조건을 빼면 지시문만 기존 작업의 초안에 옮기고 이 초안을
        지웁니다.
      </p>
      <ul>
        {other.sent.criteria?.map(({ label }, i) => (
          <li key={i}>{label}</li>
        ))}
      </ul>
    </Dialog>
  ) : (
    failed && (
      <Dialog
        open
        title="작업은 시작했습니다"
        onOpenChange={() => {}}
        footer={
          <>
            <Button disabled={save.isPending} onClick={() => done(failed.id, failed.sent)}>
              조건 저장을 건너뛰고 작업 열기
            </Button>
            <Button disabled={save.isPending} onClick={() => void saveCriteria(failed.id, failed.sent)}>
              조건만 다시 저장
            </Button>
          </>
        }
      >
        <p role="alert">
          완료 조건의 저장을 확인하지 못했습니다. 작업을 다시 시작하거나 기존 조건을 덮어쓰지 않습니다.
        </p>
        <ul>
          {failed.sent.criteria?.map(({ label }, i) => (
            <li key={i}>{label}</li>
          ))}
        </ul>
      </Dialog>
    )
  );
  return { complete, held, problem };
}
