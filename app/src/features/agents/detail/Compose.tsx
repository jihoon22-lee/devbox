import { useEffect, useRef } from "react";
import { RpcError } from "../../../rpc/client";
import { messageFor } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Kbd, TextArea } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import type { AgentTask } from "../model";
import s from "./Detail.module.css";
import { useAgentResult } from "./data";
import { composingDrafts, markSending, useDrafts, useSending } from "./drafts";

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
  const send = useRpcMutation("agents.send");
  const result = useAgentResult();
  const sending = useSending((state) => !!state.keys[agentId]);
  // Why the last instruction did not go: kept by the pane until the next one is sent.
  const [failure, setFailure] = useKept<RpcError | undefined>("compose.failure", undefined);
  const { state } = useRpcSession();
  const box = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false),
    queued = useRef(false),
    enterDown = useRef(false);
  const lifetime = useRef(0);
  // Pasted text and Enter could answer the tool's approval prompt. The draft stays editable.
  const waiting = agentState === "waiting";
  // Waiting with a live tool, the action row's [터미널에서 응답] is the one primary action: [보내기] does not look like one.
  const answerInTerminal = waiting && !disabled;
  // Changing the target cancels its queued composition intent.
  useEffect(() => {
    lifetime.current++;
    composing.current = false;
    queued.current = false;
    enterDown.current = false;
    return () => {
      lifetime.current++;
      queued.current = false;
      composingDrafts.delete(agentId);
    };
  }, [agentId]);
  useEffect(() => {
    if (focusRequest !== undefined) box.current?.focus();
  }, [focusRequest]);
  const submit = (value = box.current?.value ?? "") => {
    if (composing.current) {
      queued.current = true;
      return;
    }
    if (disabled || waiting || state !== "ready" || useSending.getState().keys[agentId] || !value.trim()) return;
    const capturedId = agentId;
    const drafts = useDrafts.getState();
    if ((drafts.text[agentId] ?? "") !== value) drafts.set(agentId, value);
    const revision = useDrafts.getState().revisions[agentId];
    markSending(capturedId, true);
    setFailure(undefined);
    void (async () => {
      try {
        const task = await send.mutateAsync({ id: capturedId, text: value.trim() });
        result(task);
        if (useDrafts.getState().revisions[capturedId] === revision) useDrafts.getState().set(capturedId, "");
      } catch (error) {
        setFailure(error instanceof RpcError ? error : new RpcError("internal"));
        if (
          error instanceof RpcError &&
          error.code === "agents.delivery_unknown" &&
          useDrafts.getState().revisions[capturedId] === revision
        ) {
          // The instruction is already reserved in history and may be delivered.
          // Consume this submission while preserving any later edit revision.
          useDrafts.getState().set(capturedId, "");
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
    <form
      className={s.compose}
      onSubmit={(event) => {
        event.preventDefault();
        if (queued.current) return;
        submit();
      }}
    >
      <TextArea
        ref={box}
        aria-label="에이전트에게 보낼 지시"
        placeholder="다음 지시를 쓰세요. Enter 줄바꿈, Ctrl+Enter 보내기"
        value={text}
        disabled={disabled}
        maxRows={10}
        onChange={(event) => useDrafts.getState().set(agentId, event.target.value)}
        onCompositionStart={() => {
          composing.current = true;
          composingDrafts.add(agentId);
        }}
        onCompositionEnd={(event) => {
          composing.current = false;
          composingDrafts.delete(agentId);
          const value = event.currentTarget.value;
          useDrafts.getState().set(agentId, value);
          if (!queued.current) return;
          const version = lifetime.current;
          queueMicrotask(() => {
            if (version !== lifetime.current || !queued.current) return;
            queued.current = false;
            // Some browsers emit input immediately after compositionend.
            submit(box.current?.value ?? value);
          });
        }}
        onKeyUp={(event) => {
          if (event.key === "Enter") enterDown.current = false;
        }}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || !event.ctrlKey) return;
          event.preventDefault();
          if (event.repeat || enterDown.current) return;
          enterDown.current = true;
          if (composing.current || event.nativeEvent.isComposing) queued.current = true;
          else if (!queued.current) submit(event.currentTarget.value);
        }}
      />
      <Button
        type="submit"
        variant={answerInTerminal ? "secondary" : "primary"}
        disabled={disabled || waiting || state !== "ready" || !text.trim() || sending}
      >
        보내기 <Kbd keys={["Ctrl", "Enter"]} />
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
    </form>
  );
}
