import { RpcError } from "../../../rpc/client";
import { messageFor } from "../../../rpc/messages";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Kbd } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { usePreferences } from "../../settings/preferences";
import type { AgentTask } from "../model";
import { ComposeBox } from "./ComposeBox";
import { keysText } from "./composeKey";
import { useAgentResult } from "./data";
import { composingDrafts, markSending, sharedDraft, stampOf, takeSent, useDrafts, useSending } from "./drafts";
import { writing } from "./writing";

export { useDrafts } from "./drafts";
export function Compose({
  agentId,
  agentState,
  disabled,
  focusRequest,
  onShowTerminal,
}: {
  agentId: string;
  agentState?: AgentTask["state"];
  disabled?: boolean;
  focusRequest?: number;
  onShowTerminal?: () => void;
}) {
  const text = useDrafts((state) => state.text[agentId] ?? "");
  const result = useAgentResult();
  const sending = useSending((state) => !!state.keys[agentId]);
  // Why the last instruction did not go: kept by the pane until the next one is sent.
  const [failure, setFailure] = useKept<RpcError | undefined>("compose.failure", undefined);
  const [problem, setProblem] = useKept<string | undefined>("compose.storage", undefined);
  const { state, client } = useRpcSession();
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  // Pasted text and Enter could answer the tool's approval prompt. The draft stays editable.
  const waiting = agentState === "waiting";
  // Waiting with a live tool, the action row's [터미널에서 응답] is the one primary action: [보내기] does not look like one.
  const answerInTerminal = waiting && !disabled;
  const submit = (value: string) => {
    if (disabled || waiting || state !== "ready" || useSending.getState().keys[agentId] || !value.trim()) return;
    const capturedId = agentId;
    const drafts = useDrafts.getState();
    if ((drafts.text[agentId] ?? "") !== value) drafts.set(agentId, value);
    const revision = useDrafts.getState().revisions[agentId] ?? 0;
    const stamp = stampOf(capturedId);
    markSending(capturedId, true);
    setFailure(undefined);
    setProblem(undefined);
    void (async () => {
      let sent: { requestId: string; version: number } | undefined;
      const consume = async () => {
        const original = sent;
        if (
          original &&
          !(await writing(() => takeSent(capturedId, value.trim(), original.version, original.requestId)))
        )
          setProblem("결과 확인 필요. 초안을 비우지 못했습니다. 터미널에서 전달 상태를 확인하세요.");
      };
      try {
        sent = await writing(() => {
          if (sharedDraft(capturedId) !== "same" || composingDrafts.has(capturedId) || stampOf(capturedId) !== stamp)
            return;
          // Give a draft from an older version a shared number on its first send.
          if (!stamp) useDrafts.getState().set(capturedId, value);
          const requestId = stampOf(capturedId);
          if (requestId && sharedDraft(capturedId) === "same")
            return { requestId, version: stamp ? revision : useDrafts.getState().revisions[capturedId]! };
        });
        if (!sent) {
          setProblem("초안의 저장 상태가 달라 보내지 않았습니다. 다른 창의 글과 저장 공간을 확인하세요.");
          return;
        }
        const task = await client.call(
          "agents.send",
          { id: capturedId, text: value.trim() },
          { clientRequestId: sent.requestId },
        );
        result(task);
        await consume();
      } catch (error) {
        setFailure(error instanceof RpcError ? error : new RpcError("internal"));
        if (error instanceof RpcError && error.code === "agents.delivery_unknown") {
          // The instruction is already reserved in history and may be delivered.
          // Consume this submission while preserving any later edit revision.
          await consume();
        } else if (error instanceof RpcError && error.code !== "connection_lost" && error.code !== "internal") {
          // The daemon remembers definitive refusals under their number too.
          await writing(() => {
            if (sent && stampOf(capturedId) === sent.requestId && sharedDraft(capturedId) === "same")
              useDrafts.getState().set(capturedId, value);
          });
        }
      } finally {
        markSending(capturedId, false);
      }
    })();
  };
  const error = failure && messageFor(failure.code, failure.detail);
  // The daemon can refuse on what the screen shows before the task's state says so; the waiting
  // notice has the button once it does.
  const toTerminal =
    !waiting &&
    onShowTerminal &&
    (failure?.code === "agents.awaiting_input" || failure?.code === "agents.tool_starting");
  return (
    <ComposeBox
      draftId={agentId}
      placeholder={`다음 지시를 쓰세요. ${keysText(enterSends, "보내기")}`}
      disabled={disabled}
      focusRequest={focusRequest}
      onSubmit={submit}
    >
      <Button
        type="submit"
        variant={answerInTerminal ? "secondary" : "primary"}
        disabled={disabled || waiting || state !== "ready" || !text.trim() || sending}
      >
        보내기 <Kbd keys={enterSends ? ["Enter"] : ["Ctrl", "Enter"]} />
      </Button>
      {waiting && (
        <p role="status">
          에이전트가 터미널에서 선택을 기다리는 동안에는 보낼 수 없습니다.{" "}
          {onShowTerminal && (
            <Button size="sm" onClick={onShowTerminal}>
              터미널 보기
            </Button>
          )}
        </p>
      )}
      {error && (
        <p role="alert">
          {error.title} {error.action}
          {failure?.diagnosticId && ` · 진단 ${failure.diagnosticId}`}
          {toTerminal && (
            <>
              {" "}
              <Button size="sm" onClick={onShowTerminal}>
                터미널 보기
              </Button>
            </>
          )}
        </p>
      )}
      {problem && <p role="alert">{problem}</p>}
    </ComposeBox>
  );
}
