import { useRef } from "react";
import { messageFor } from "../../rpc/messages";
import { useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { useAgentResult } from "./detail/data";
import type { AgentTask } from "./model";
import { useTerminalPlan } from "./past/ResumeTerminal";

export function ConversationRecovery({
  task,
  onPress,
  onStart,
  disabled,
}: {
  task: AgentTask;
  onPress?: () => void;
  onStart?: () => void;
  disabled?: boolean;
}) {
  const consent = useTerminalPlan();
  const recover = useRpcMutation("agents.recover_conversation");
  const { state } = useRpcSession();
  const apply = useAgentResult();
  const pending = useRef(false);
  const blocked = disabled || consent.isPending || recover.isPending || state !== "ready";
  const choose = async (action: "startNew" | "archive") => {
    if (pending.current || blocked) return;
    pending.current = true;
    try {
      let plan: string | undefined;
      if (action === "startNew") {
        if (task.wasChat) {
          plan = await consent.confirm(task, true);
          if (!plan) return;
        }
        onPress?.();
      }
      apply(await recover.mutateAsync({ id: task.id, updatedMs: task.updatedMs, action, ...(plan && { plan }) }));
      if (action === "startNew") onStart?.();
    } catch {
      /* The typed failure stays next to the available choices. */
    } finally {
      pending.current = false;
    }
  };
  const failure = consent.error ?? recover.error;
  const error = failure && messageFor(failure.code, failure.detail);
  return (
    <>
      <Button size="sm" disabled={blocked} onClick={() => void choose("startNew")}>
        새 대화로 시작
      </Button>
      <Button
        size="sm"
        disabled={blocked}
        title="작업 폴더와 브랜치를 보존하고 목록에서 숨깁니다."
        onClick={() => void choose("archive")}
      >
        목록에서 정리
      </Button>
      {consent.dialog}
      {error && (
        <p role="alert">
          {error.title} {error.action}
        </p>
      )}
    </>
  );
}
