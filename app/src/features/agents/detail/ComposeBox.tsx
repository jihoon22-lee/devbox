import { type ReactNode, useEffect, useRef } from "react";
import { TextArea } from "../../../ui";
import s from "./Detail.module.css";
import { composingDrafts, useDrafts } from "./drafts";
import { useComposeKeys } from "./useComposeKeys";

/**
 * The box an instruction is written in, with its draft. Its keys and a submit button go one way:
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
  const { field, submit } = useComposeKeys(draftId, () => onSubmit(box.current?.value ?? ""));
  useEffect(() => () => void composingDrafts.delete(draftId), [draftId]);
  useEffect(() => {
    if (focusRequest !== undefined) box.current?.focus();
  }, [focusRequest]);
  return (
    <form
      className={s.compose}
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <TextArea
        {...field}
        ref={box}
        aria-label="에이전트에게 보낼 지시"
        placeholder={placeholder}
        value={text}
        disabled={disabled}
        maxRows={10}
        onChange={(event) => useDrafts.getState().set(draftId, event.target.value)}
        onCompositionStart={(event) => {
          composingDrafts.add(draftId);
          field.onCompositionStart(event);
        }}
        onCompositionEnd={(event) => {
          composingDrafts.delete(draftId);
          useDrafts.getState().set(draftId, event.currentTarget.value);
          field.onCompositionEnd(event);
        }}
      />
      {children}
    </form>
  );
}
