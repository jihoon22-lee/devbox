import { RpcError } from "../../../rpc/client";
import { messageFor } from "../../../rpc/messages";
import { mutationOptions } from "../../../rpc/mutationAttempt";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Kbd } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { usePreferences } from "../../settings/preferences";
import { hasReferences } from "../context/model";
import type { AgentTask } from "../model";
import { ComposeBox } from "./ComposeBox";
import { type CliAttempt, cliRefusals, prepareCli } from "./cliSubmission";
import { keysText } from "./composeKey";
import { useAgentRefresh, useAgentResult } from "./data";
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
  const refresh = useAgentRefresh();
  const sending = useSending((state) => !!state.keys[agentId]);
  const attempted = useDrafts((drafts) => !!drafts.text[agentId] && !!drafts.cliAttempts?.[agentId]);
  // Why the last instruction did not go: kept by the pane until the next one is sent.
  const [failure, setFailure] = useKept<RpcError | undefined>("compose.failure", undefined);
  const [problem, setProblem] = useKept<string | undefined>("compose.storage", undefined);
  const { state, client } = useRpcSession();
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  // Pasted text and Enter could answer the tool's approval prompt. The draft stays editable.
  const waiting = agentState === "waiting";
  // Waiting with a live tool, the action row's [터미널에서 응답] is the one primary action: [보내기] does not look like one.
  const answerInTerminal = waiting && !disabled;
  const submit = (value: string, checkOnly = false) => {
    if (
      disabled ||
      (waiting && !checkOnly) ||
      state !== "ready" ||
      useSending.getState().keys[agentId] ||
      !value.trim()
    )
      return;
    const capturedId = agentId;
    markSending(capturedId, true);
    setFailure(undefined);
    setProblem(undefined);
    void (async () => {
      let sent: CliAttempt | undefined;
      const consume = async () => {
        const original = sent;
        if (
          original &&
          !(await writing(() => takeSent(capturedId, value.trim(), original.version, original.requestId)))
        )
          setProblem("전송 결과를 저장하지 못해 초안을 남겼습니다.");
      };
      try {
        if (!checkOnly && hasReferences(value)) {
          const generation = client.welcomeCount;
          const checked = await client.call("secrets.mask", { text: value.trim() });
          if (
            checked.count ||
            checked.text !== value.trim() ||
            client.welcomeCount !== generation ||
            client.state !== "ready"
          ) {
            setProblem("비밀 값이나 연결이 달라 전송하지 않았습니다. 자료를 다시 확인하세요.");
            return;
          }
        }
        sent = await prepareCli(client, capturedId, value, checkOnly);
        if (!sent) {
          setProblem("초안의 저장 상태가 달라 보내지 않았습니다. 다른 창의 글과 저장 공간을 확인하세요.");
          return;
        }
        if (checkOnly !== (sent.action === "verify")) return;
        const task = await client.call(
          "agents.send",
          { id: capturedId, text: value.trim() },
          mutationOptions(client, sent, checkOnly),
        );
        // A historical receipt must not overwrite a newer task snapshot.
        if (checkOnly) refresh(capturedId);
        else result(task);
        await consume();
      } catch (error) {
        setFailure(error instanceof RpcError ? error : new RpcError("internal"));
        if (error instanceof RpcError && error.code === "result_unknown") refresh(capturedId);
        else if (error instanceof RpcError && error.code === "agents.delivery_unknown") {
          // The instruction is already reserved in history and may be delivered.
          // Consume this submission while preserving any later edit revision.
          await consume();
        } else if (error instanceof RpcError && cliRefusals.has(error.code)) {
          // The daemon remembers definitive refusals under their number too.
          await writing(() => {
            if (
              sent &&
              (sent.action === "send" || error.code.startsWith("agents.")) &&
              !composingDrafts.has(capturedId) &&
              stampOf(capturedId) === sent.requestId &&
              sharedDraft(capturedId) === "same"
            )
              useDrafts.getState().set(capturedId, value);
          });
        }
      } finally {
        markSending(capturedId, false);
      }
    })();
  };
  const verify = attempted && !sending;
  const error = verify
    ? {
        title:
          problem ??
          (failure?.code === "result_unknown"
            ? messageFor(failure.code, failure.detail).title
            : "이 초안에서 보낸 지시의 전달 확인이 필요합니다."),
        action: "터미널에서 전달 여부를 확인하세요. 다시 보내려면 내용을 직접 고치거나 새로 입력하세요.",
      }
    : failure && messageFor(failure.code, failure.detail);
  // The daemon can refuse on what the screen shows before the task's state says so; the waiting
  // notice has the button once it does.
  const toTerminal =
    !waiting &&
    onShowTerminal &&
    (verify || failure?.code === "agents.awaiting_input" || failure?.code === "agents.tool_starting");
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
        disabled={disabled || waiting || state !== "ready" || !text.trim() || sending || attempted}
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
          {verify && (
            <Button type="button" size="sm" disabled={disabled || state !== "ready"} onClick={() => submit(text, true)}>
              전송 결과 확인
            </Button>
          )}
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
      {problem && !verify && <p role="alert">{problem}</p>}
    </ComposeBox>
  );
}
