import { useState } from "react";
import { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { Banner, Button, ConfirmDialog } from "../../../ui";
import { closingNote } from "../chat/closingNote";
import { useAskFirst } from "../chat/useAskFirst";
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
export function EndSession({ task, running, onClose }: { task: AgentTask; running: boolean; onClose: () => void }) {
  const close = useRpcMutation("agents.close");
  const apply = useAgentResult();
  const ask = useAskFirst();
  // What the dialog said is what is sent: only the daemon's refusal changes it.
  const [stopRunning, setStopRunning] = useState(running);
  const [error, setError] = useState("");
  // How often the daemon answered that the tool runs after all.
  const [askedAgain, setAskedAgain] = useState(0);
  const end = async () => {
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
  // A launch while the dialog is open does not mean the work folder disappeared.
  const [starting] = useState(() => startingChat(task));
  const cancel = starting ? "아직 지시를 보내지 않았다면 시작을 취소합니다. " : "";
  const ends = isChat(task)
    ? `${cancel}이 대화를 끝냅니다. 답변 중이거나 도구가 실행해 둔 프로그램이 남아 있으면 먼저 보여 주고 다시 묻습니다. 끝낸 뒤에는 이 대화에 지시할 수 없습니다.${closingNote(task)}`
    : `${stopRunning ? "실행 중인 도구를 끝냅니다. " : ""}작업의 터미널과 그 안에서 실행 중인 프로그램도 함께 끝납니다.`;
  const left = task.worktreePath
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
        disabled={close.isPending || ask.asking}
        onConfirm={() => void end()}
        // The request is already sent: closing now would hide its answer.
        onCancel={() => !close.isPending && onClose()}
        cancelDisabled={close.isPending}
        focusCancel={askedAgain}
      >
        {/* A changed description is not read out by itself. */}
        {askedAgain > 0 && !error && <p role="alert">{messageText("agents.tool_running")}</p>}
        {error && <p role="alert">{error}</p>}
      </ConfirmDialog>
      {ask.dialogs}
    </>
  );
}
