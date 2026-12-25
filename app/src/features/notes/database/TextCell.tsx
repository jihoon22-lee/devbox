import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { watchKeys } from "../../documents/composition";
import type { EditorProps } from "./CellEditor";
import { readInput } from "./cellInput";
import s from "./database.module.css";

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
  const touched = useRef(false);
  const latest = useRef(props);
  useLayoutEffect(() => {
    latest.current = props;
  });
  const finish = useCallback((input: Input, then: "stay" | "next" | "previous", leaving: boolean) => {
    if (done.current) return;
    const typed = input.value;
    const actions = latest.current;
    if (leaving && !touched.current) {
      done.current = true;
      actions.onCancel();
      return;
    }
    const result = readInput(actions.field, typed);
    if ("problem" in result && !leaving) {
      warn(result.problem);
      return;
    }
    done.current = true;
    if ("problem" in result) actions.onInvalid(typed);
    else actions.onSave(result.value, then);
  }, []);
  useLayoutEffect(() => {
    const input = root.current!.querySelector<Input>("textarea,input")!;
    const watch = watchKeys(input);
    keys.current = watch;
    input.focus({ preventScroll: true });
    if (input.type !== "date") input.select();
    grow(input);
    return () => {
      watch.stop();
      // React does not bubble a blur for a detached field. StrictMode also cleans up an untouched mount.
      if (touched.current && input.value !== initial) finish(input, "stay", true);
    };
  }, [initial, finish]);
  const attrs = {
    "aria-label": label,
    "aria-invalid": !!error,
    defaultValue: initial,
    onChange: (event: React.ChangeEvent<Input>) => {
      touched.current = true;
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
