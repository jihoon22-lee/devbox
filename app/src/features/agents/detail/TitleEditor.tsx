import { type KeyboardEvent, useEffect, useRef } from "react";
import type { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { Button } from "../../../ui";
import { useKept, useKeptRef } from "../../../workbench/kept";
import type { AgentTask } from "../model";
import s from "./Detail.module.css";
import { useAgentResult } from "./data";

/** The header's title, and the input it turns into. */
export function TitleEditor({ task }: { task: AgentTask }) {
  // `expect` is the title the user has seen: a rename made meanwhile is refused and shown first.
  // Kept by the pane: a half-typed title stays while its tab is hidden.
  const [draft, setDraft] = useKept<{ text: string; expect: string } | undefined>("title.draft", undefined);
  const saving = useKeptRef("title.saving", false);
  const save = useRpcMutation("agents.set_title");
  const apply = useAgentResult();
  const input = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef(false);
  // Only the press that opens the input takes the focus, not a tab that comes back with it.
  const takeFocus = useRef(false);
  const editing = draft !== undefined;
  useEffect(() => {
    if (editing) {
      if (takeFocus.current) input.current?.focus();
      takeFocus.current = false;
    } else if (returnFocus.current) {
      returnFocus.current = false;
      opener.current?.focus();
    }
  }, [editing]);

  if (!draft) {
    return (
      <>
        <h1>{task.title}</h1>
        <Button
          ref={opener}
          size="sm"
          onClick={() => {
            takeFocus.current = true;
            setDraft({ text: task.title, expect: task.title });
          }}
        >
          제목 고치기
        </Button>
      </>
    );
  }
  const close = () => {
    // A save that answers late does not take the focus from where the user has gone since.
    const active = document.activeElement;
    returnFocus.current = active === document.body || !!box.current?.contains(active);
    save.reset();
    setDraft(undefined);
  };
  // After the await, not a callback of `mutate`: that one is not called once the tab is hidden.
  const submit = async () => {
    if (saving.current) return;
    saving.current = true;
    try {
      apply(await save.mutateAsync({ id: task.id, title: draft.text, expect: { title: draft.expect } }));
      close();
    } catch (error) {
      const { code, detail } = error as RpcError;
      // Answered to a hidden tab, the refusal was never seen: the next save is refused again.
      if (code !== "agents.title_changed" || !box.current) return;
      const { title } = detail as { title: string };
      setDraft((current) => current && { ...current, expect: title });
    } finally {
      saving.current = false;
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    // Enter and Escape during a composition belong to the input method.
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    if (event.key === "Enter") submit();
    // The request is already sent: closing now would hide it and drop the typed text.
    else if (event.key === "Escape") {
      if (!save.isPending) close();
    } else return;
    event.preventDefault();
  };
  return (
    <div ref={box} className={s.titleEdit}>
      <input
        ref={input}
        aria-label="작업 제목"
        value={draft.text}
        onChange={(event) => setDraft({ ...draft, text: event.target.value })}
        onKeyDown={onKeyDown}
      />
      <Button size="sm" variant="primary" disabled={save.isPending} onClick={submit}>
        저장
      </Button>
      <Button size="sm" disabled={save.isPending} onClick={close}>
        취소
      </Button>
      {save.error && <p role="alert">{messageText(save.error.code, save.error.detail, save.error.diagnosticId)}</p>}
    </div>
  );
}
