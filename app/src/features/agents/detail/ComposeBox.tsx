import { type ReactNode, useEffect, useRef } from "react";
import { TextArea } from "../../../ui";
import s from "./Detail.module.css";
import { composingDrafts, useDrafts } from "./drafts";

/**
 * The box an instruction is written in, with its draft. Ctrl+Enter and a submit button go one way:
 * a text still being composed (Korean input) is submitted once the composition is finished.
 */
export function ComposeBox({
  draftId,
  placeholder,
  disabled,
  focusRequest,
  onSubmit,
  children,
}: {
  draftId: string;
  placeholder: string;
  disabled?: boolean;
  focusRequest?: number;
  /** A finished text, once per press. */
  onSubmit(value: string): void;
  /** The buttons and what is said under them. */
  children: ReactNode;
}): ReactNode {
  const text = useDrafts((state) => state.text[draftId] ?? "");
  const box = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false),
    queued = useRef(false),
    enterDown = useRef(false);
  const lifetime = useRef(0);
  // Changing the target cancels its queued composition intent.
  useEffect(() => {
    lifetime.current++;
    composing.current = false;
    queued.current = false;
    enterDown.current = false;
    return () => {
      lifetime.current++;
      queued.current = false;
      composingDrafts.delete(draftId);
    };
  }, [draftId]);
  useEffect(() => {
    if (focusRequest !== undefined) box.current?.focus();
  }, [focusRequest]);
  const submit = (value = box.current?.value ?? "") => {
    if (composing.current) {
      queued.current = true;
      return;
    }
    onSubmit(value);
  };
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
        placeholder={placeholder}
        value={text}
        disabled={disabled}
        maxRows={10}
        onChange={(event) => useDrafts.getState().set(draftId, event.target.value)}
        onCompositionStart={() => {
          composing.current = true;
          composingDrafts.add(draftId);
        }}
        onCompositionEnd={(event) => {
          composing.current = false;
          composingDrafts.delete(draftId);
          const value = event.currentTarget.value;
          useDrafts.getState().set(draftId, value);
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
      {children}
    </form>
  );
}
