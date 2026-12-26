import { useState } from "react";
import { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button, ConfirmDialog } from "../../../ui";
import { closingNote } from "../chat/closingNote";
import { feedOf } from "../chat/feed";
import { useAskFirst } from "../chat/useAskFirst";
import { useConversation } from "../chat/useFeed";
import { activeChildren } from "../delegation/childText";
import { useChildrenQuery } from "../delegation/useChildren";
import { type AgentTask, isChat } from "../model";
import { useAgentResult } from "./data";

/** The tasks `agents.close` takes: no work folder to remove. Any other is closed by a discard or a merge. */
export function endsInPlace(task: AgentTask) {
  if (task.location === "managed" || task.location === "directory") return true;
  return task.location === "project" && !task.worktreePath && !task.branch && !task.baseBranch;
}

/** The confirmation of [세션 끝내기]. Mounted only while open. */
export function EndSession({ task, running, onClose }: { task: AgentTask; running: boolean; onClose: () => void }) {
  const close = useRpcMutation("agents.close");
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
  // How often the daemon answered that the tool runs after all.
  const [askedAgain, setAskedAgain] = useState(0);
  const end = async () => {
    if (required) return;
    setError("");
    try {
      // A conversation is first sent without a confirmation: the daemon lists what still runs.
      const closed = isChat(task)
        ? await ask.run("세션 끝내기", (answers) => close.mutateAsync({ id: task.id, stopRunning: false, ...answers }))
        : await close.mutateAsync({ id: task.id, stopRunning });
      if (!closed) return;
      apply(closed);
      onClose();
    } catch (reason) {
      const failure = reason instanceof RpcError ? reason : new RpcError("internal");
      if (failure.code === "agents.tool_running") {
        setStopRunning(true);
        setAskedAgain((count) => count + 1);
      } else setError(messageText(failure.code, failure.detail, failure.diagnosticId));
    }
  };
  // A conversation has no terminal, and whether its tool runs or not the daemon may ask once more.
  const ends = isChat(task)
    ? `이 대화를 끝냅니다. 답변 중이거나 도구가 실행해 둔 프로그램이 남아 있으면 먼저 보여 주고 다시 묻습니다. 끝낸 뒤에는 이 대화에 지시할 수 없습니다.${closingNote(task)}${children}`
    : `${stopRunning ? "실행 중인 도구를 끝냅니다. " : ""}작업의 터미널과 그 안에서 실행 중인 프로그램도 함께 끝납니다.`;
  return (
    <>
      <ConfirmDialog
        open
        title={`세션 끝내기 · ${task.title}`}
        body={`${ends} 폴더와 파일은 그대로 남습니다: ${task.workdir}`}
        confirmLabel="세션 끝내기"
        disabled={!!required || close.isPending || ask.asking}
        onConfirm={() => void end()}
        // The request is already sent: closing now would hide its answer.
        onCancel={() => !close.isPending && onClose()}
        cancelDisabled={close.isPending}
        focusCancel={askedAgain}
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
