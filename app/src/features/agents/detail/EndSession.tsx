import { useState } from "react";
import { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { ConfirmDialog } from "../../../ui";
import type { AgentTask } from "../model";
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
  // What the dialog said is what is sent: only the daemon's refusal changes it.
  const [stopRunning, setStopRunning] = useState(running);
  const [error, setError] = useState("");
  const end = async () => {
    setError("");
    try {
      apply(await close.mutateAsync({ id: task.id, stopRunning }));
      onClose();
    } catch (reason) {
      const failure = reason instanceof RpcError ? reason : new RpcError("internal");
      if (failure.code === "agents.tool_running") setStopRunning(true);
      else setError(messageText(failure.code, failure.detail, failure.diagnosticId));
    }
  };
  const first = stopRunning ? "실행 중인 도구를 끝냅니다." : "이 작업이 띄운 프로그램이 남아 있으면 함께 끝냅니다.";
  return (
    <ConfirmDialog
      open
      title={`세션 끝내기 · ${task.title}`}
      body={`${first} 폴더와 파일은 그대로 남습니다: ${task.workdir}`}
      confirmLabel="세션 끝내기"
      disabled={close.isPending}
      onConfirm={() => void end()}
      // The request is already sent: closing now would hide its answer.
      onCancel={() => !close.isPending && onClose()}
    >
      {error && <p role="alert">{error}</p>}
    </ConfirmDialog>
  );
}
