import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { watchKeys } from "../../documents/composition";
import type { EditorProps } from "./CellEditor";
import { readInput } from "./cellInput";
import s from "./database.module.css";
import { registerCell } from "./rowChanges";

type Input = HTMLTextAreaElement | HTMLInputElement;
function grow(input: Input) {
  if (!(input instanceof HTMLTextAreaElement)) return;
  input.style.height = "auto";
  input.style.height = input.scrollHeight + 4 + "px";
}

export function TextCell(props: EditorProps) {
  const { field, cell, label } = props;
  const initial = typeof cell?.value === "string" ? cell.value : "";
  const [error, warn] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const keys = useRef<ReturnType<typeof watchKeys>>(undefined);
  const done = useRef(false);
  const displayed = useRef("");
  const latest = useRef(props);
  useLayoutEffect(() => {
    latest.current = props;
  });
  const finish = useCallback((input: Input, then: "stay" | "next" | "previous", leaving: boolean) => {
    if (done.current) return;
    const typed = input.value;
    const actions = latest.current;
    const partial = input.validity.badInput;
    if (!partial && typed === displayed.current) {
      done.current = true;
      if (!leaving && actions.onUnchanged) actions.onUnchanged(then);
      else actions.onCancel();
      return;
    }
    const result = partial ? { problem: "날짜를 끝까지 적어 주세요." } : readInput(actions.field, typed);
    if ("problem" in result && !leaving) {
      warn(result.problem);
      return;
    }
    done.current = true;
    if ("problem" in result) actions.onInvalid(partial ? "입력 중인 날짜" : typed);
    else actions.onSave(result.value, then);
  }, []);
  useLayoutEffect(() => {
    const input = root.current!.querySelector<Input>("textarea,input")!;
    displayed.current = input.value;
    const watch = watchKeys(input);
    keys.current = watch;
    input.focus({ preventScroll: true });
    if (input.type !== "date") input.select();
    grow(input);
    const unregister = registerCell(() => {
      // Blur commits the last composed syllable before reading the native control.
      input.blur();
      finish(input, "stay", true);
    });
    return () => {
      unregister();
      watch.stop();
      // React does not bubble a blur for a detached field. StrictMode also cleans up an untouched mount.
      if (input.validity.badInput || input.value !== displayed.current) finish(input, "stay", true);
    };
  }, [finish]);
  const attrs = {
    "aria-label": label,
    "aria-invalid": !!error,
    defaultValue: initial,
    onChange: (event: React.ChangeEvent<Input>) => {
      grow(event.currentTarget);
      warn("");
    },
    onBlur: (event: React.FocusEvent<Input>) => finish(event.currentTarget, "stay", true),
    onKeyDown: (event: React.KeyboardEvent<Input>) => {
      event.stopPropagation();
      const { key, shiftKey } = event;
      if (event.nativeEvent.isComposing || event.keyCode === 229 || keys.current?.composing()) return;
      if (keys.current?.held()) {
        if (key === "Enter" || key === "Tab" || key === "Escape") event.preventDefault();
        return;
      }
      if (key === "Escape") {
        event.preventDefault();
        if (!done.current) {
          done.current = true;
          latest.current.onCancel();
        }
      } else if (
        key === "Tab" ||
        (key === "Enter" && !(shiftKey && event.currentTarget instanceof HTMLTextAreaElement))
      ) {
        event.preventDefault();
        finish(event.currentTarget, key === "Tab" ? (shiftKey ? "previous" : "next") : "stay", false);
      }
    },
  };
  return (
    <div className={s.edit} ref={root}>
      {field.type === "text" || field.type === "url" ? (
        <textarea rows={1} {...attrs} />
      ) : field.type === "date" ? (
        <input type="date" {...attrs} />
      ) : (
        <input inputMode="decimal" {...attrs} />
      )}
      {error && <div role="alert">{error}</div>}
    </div>
  );
}
