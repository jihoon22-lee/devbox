import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { messageFor } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { Button } from "../../../ui";
import type { AgentTask } from "../model";
import s from "./Detail.module.css";
import { useAgentResult } from "./data";

/** The header's title, and the input it turns into. */
export function TitleEditor({ task }: { task: AgentTask }) {
  // `expect` is the title the user has seen: a rename made meanwhile is refused and shown first.
  const [draft, setDraft] = useState<{ text: string; expect: string }>();
  const save = useRpcMutation("agents.set_title");
  const apply = useAgentResult();
  const input = useRef<HTMLInputElement>(null);
  const editing = draft !== undefined;
  useEffect(() => {
    if (editing) input.current?.focus();
  }, [editing]);

  if (!draft) {
    return (
      <>
        <h1>{task.title}</h1>
        <Button size="sm" onClick={() => setDraft({ text: task.title, expect: task.title })}>
          제목 고치기
        </Button>
      </>
    );
  }
  const close = () => {
    save.reset();
    setDraft(undefined);
  };
  const submit = () => {
    if (save.isPending) return;
    save.mutate(
      { id: task.id, title: draft.text, expect: { title: draft.expect } },
      {
        onSuccess: (renamed) => {
          apply(renamed);
          close();
        },
        onError: (error) => {
          if (error.code !== "agents.title_changed") return;
          const { title } = error.detail as { title: string };
          setDraft((current) => current && { ...current, expect: title });
        },
      },
    );
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    // Enter and Escape during a composition belong to the input method.
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    if (event.key === "Enter") submit();
    else if (event.key === "Escape") close();
    else return;
    event.preventDefault();
  };
  const error = save.error && messageFor(save.error.code, save.error.detail);
  return (
    <div className={s.titleEdit}>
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
      <Button size="sm" onClick={close}>
        취소
      </Button>
      {error && (
        <p role="alert">
          {error.title} {error.action}
          {save.error?.diagnosticId && ` · 진단 ${save.error.diagnosticId}`}
        </p>
      )}
    </div>
  );
}
