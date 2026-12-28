import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { Banner, Button, ConfirmDialog } from "../../../ui";
import { closingNote } from "../chat/closingNote";
import { feedOf } from "../chat/feed";
import { useAskFirst } from "../chat/useAskFirst";
import { useConversation } from "../chat/useFeed";
import { activeChildren } from "../delegation/childText";
import { useChildrenQuery } from "../delegation/useChildren";
import { type AgentTask, isChat } from "../model";
import { useAgentResult } from "./data";

function startingChat(task: AgentTask) {
  return (
    isChat(task) &&
    task.state === "preparing" &&
    task.chat?.generation === 0 &&
    task.chat.process === "starting" &&
    !task.chat.unknown
  );
}

/** No work folder to remove, including a cancelled start that keeps the new work folder. */
export function endsInPlace(task: AgentTask) {
  if (task.location === "worktree") return startingChat(task);
  if (task.location === "managed" || task.location === "directory") return true;
  return task.location === "project" && !task.worktreePath && !task.branch && !task.baseBranch;
}

/** The menu can be folded away with the task information. */
export function MissingWorktree({ blocked, onEnd }: { blocked: boolean; onEnd: () => void }) {
  return (
    <Banner
      tone="warn"
      actions={
        <Button size="sm" disabled={blocked} onClick={onEnd}>
          세션 끝내기
        </Button>
      }
    >
      {messageText("agents.worktree_gone")}
    </Banner>
  );
}

/** The confirmation of [세션 끝내기]. Mounted only while open. */
export function EndSession({
  task,
  running,
  missingGit,
  onClose,
}: {
  task: AgentTask;
  running: boolean;
  missingGit?: boolean;
  onClose: () => void;
}) {
  const close = useRpcMutation("agents.close");
  const changed = close.error?.code === "agents.close_unavailable";
  const qc = useQueryClient();
  const apply = useAgentResult();
  const known = useConversation(feedOf(useRpc(), task.id), (chat) => chat.delegates);
  const chat = useRpcQuery(
    "agents.conversation",
    { id: task.id },
    { enabled: isChat(task) && known === undefined, staleTime: 0 },
  );
  const readChat = isChat(task) && known === undefined;
  const delegates = isChat(task) && !!(known ?? chat.data?.delegates);
  const list = useChildrenQuery(task.id, delegates);
  const required =
    readChat && (chat.isError || chat.isFetching || !chat.data)
      ? chat
      : delegates && (list.isError || list.isFetching || !list.data)
        ? list
        : undefined;
  const count = delegates ? activeChildren(list.data).length : 0;
  const children = count ? " 맡긴 작업 " + count + "개는 계속 실행됩니다. 멈추려면 먼저 [모두 중단]을 누르세요." : "";
  const ask = useAskFirst();
  // What the dialog said is what is sent: only the daemon's refusal changes it.
  const [stopRunning, setStopRunning] = useState(running);
  const [error, setError] = useState("");
  // Prompt again on a running tool. A changed folder needs a new confirmation.
  const [askedAgain, setAskedAgain] = useState(0);
  const end = async () => {
    if (required || changed) return;
    setError("");
    try {
      const request = { id: task.id, ...(missingGit && task.location === "worktree" ? { missingGit: true } : {}) };
      // A conversation first asks the daemon what still runs.
      const closed = isChat(task)
        ? await ask.run("세션 끝내기", (answers) => close.mutateAsync({ ...request, stopRunning: false, ...answers }))
        : await close.mutateAsync({ ...request, stopRunning });
      if (!closed) return;
      apply(closed);
      onClose();
    } catch (reason) {
      const failure = reason instanceof RpcError ? reason : new RpcError("internal");
      if (failure.code === "agents.tool_running") {
        setStopRunning(true);
        setAskedAgain((count) => count + 1);
      } else {
        if (failure.code === "agents.close_unavailable") {
          if (task.worktreePath)
            void qc.invalidateQueries({ queryKey: ["agents.rebase_status", { id: task.id }], exact: true });
          setAskedAgain((count) => count + 1);
        }
        setError(messageText(failure.code, failure.detail, failure.diagnosticId));
      }
    }
  };
  // A launch while the dialog is open does not mean the work folder disappeared.
  const [starting] = useState(() => startingChat(task));
  const cancel = starting ? "아직 지시를 보내지 않았다면 시작을 취소합니다. " : "";
  const ends = isChat(task)
    ? `${cancel}이 대화를 끝냅니다. 답변 중이거나 도구가 실행해 둔 프로그램이 남아 있으면 먼저 보여 주고 다시 묻습니다. 끝낸 뒤에는 이 대화에 지시할 수 없습니다.${closingNote(task)}${children}`
    : `${stopRunning ? "실행 중인 도구를 끝냅니다. " : ""}작업의 터미널과 그 안에서 실행 중인 프로그램도 함께 끝납니다.`;
  const left = missingGit
    ? `Git에서 비교할 커밋이 없어 변경 내용을 확인할 수 없습니다. 세션만 끝내고 폴더와 파일, 작업 기록은 그대로 남깁니다. ${task.workdir}`
    : task.worktreePath
      ? starting
        ? `이미 만든 작업 폴더와 ${task.branch} 브랜치, 작업 기록은 그대로 남습니다.`
        : `${messageText("agents.worktree_gone")} 세션만 끝냅니다. ${task.branch} 브랜치와 Git 등록, 작업 기록은 그대로 남습니다.`
      : `폴더와 파일은 그대로 남습니다: ${task.workdir}`;
  return (
    <>
      <ConfirmDialog
        open
        title={`세션 끝내기 · ${task.title}`}
        body={`${ends} ${left}`}
        confirmLabel="세션 끝내기"
        disabled={!!required || changed || close.isPending || ask.asking}
        onConfirm={() => void end()}
        // The request is already sent: closing now would hide its answer.
        onCancel={() => !close.isPending && onClose()}
        cancelDisabled={close.isPending}
        focusCancel={close.isPending ? 0 : askedAgain}
      >
        {required &&
          (required.isError ? (
            <p role="alert">
              맡긴 작업을 확인하지 못했습니다.{" "}
              <Button size="sm" onClick={() => void required.refetch()}>
                다시 확인
              </Button>
            </p>
          ) : (
            <p role="status">맡긴 작업을 확인하는 중…</p>
          ))}
        {/* A changed description is not read out by itself. */}
        {askedAgain > 0 && !error && <p role="alert">{messageText("agents.tool_running")}</p>}
        {error && <p role="alert">{error}</p>}
      </ConfirmDialog>
      {ask.dialogs}
    </>
  );
}
