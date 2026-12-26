import { type ReactNode, useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { CellValue, Field } from "../../../rpc/gen/rpc";
import { watchKeys } from "../../documents/composition";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import type { EditorProps } from "./CellEditor";
import { sameValue } from "./cellInput";
import s from "./database.module.css";
import { registerCell, useRowChanges } from "./rowChanges";

interface Props {
  label: string;
  field: Field;
  value: string | null;
  at: DOMRect;
  onChoose(value: string | null): void;
  onClose(): void;
  editor?: { value: CellValue | null; onSave: EditorProps["onSave"]; onUnchanged?: EditorProps["onUnchanged"] };
}
export function OptionList({ label, field, value, at, onChoose, onClose, editor }: Props): ReactNode {
  const root = useRef<HTMLDivElement>(null);
  const id = useId();
  const [query, search] = useState("");
  const multi = field.type === "multi";
  const editing = !!editor;
  const frozen = useRowChanges((s) => s.frozen);
  const [initial] = useState(() => (Array.isArray(editor?.value) ? editor.value : value ? [value] : []));
  const [selected, select] = useState(initial);
  const choices = field.options ?? [];
  const missing = multi
    ? initial.filter((v) => !choices.some((o) => o.value === v)).map((v) => ({ name: v, value: v }))
    : [];
  const options = multi
    ? [...choices, ...missing]
    : editor
      ? [{ name: "값 없음", value: null }, ...choices]
      : [...choices, { name: "미지정", value: null }];
  const [chosen, pick] = useState(multi ? options[0]?.value : value);
  const items = options.filter((o) => visible(o.name).toLowerCase().includes(query.toLowerCase()));
  const index = Math.max(
    0,
    items.findIndex((o) => o.value === chosen),
  );
  const active = items.length ? id + "-" + index : undefined;
  const [find] = useState(options.length > 8);
  const scale = Number(document.documentElement.style.zoom) || 1;
  const watch = useRef<ReturnType<typeof watchKeys>>(undefined);
  const done = useRef(false);
  const draft = useRef(initial);
  const navigated = useRef(false);
  const actions = useRef({ editor, onChoose, onClose });
  useLayoutEffect(() => {
    actions.current = { editor, onChoose, onClose };
  });
  const finish = useCallback(
    (kind: "cancel" | "stay" | "previous" | "next", choice?: string | null) => {
      if (done.current) return;
      done.current = true;
      const { editor, onChoose, onClose } = actions.current;
      if (kind === "cancel") onClose();
      else if (editor?.onUnchanged && (multi ? draft.current === initial : !navigated.current && choice == null))
        editor.onUnchanged(kind);
      else if (editor) editor.onSave(multi ? (draft.current.length ? draft.current : null) : (choice ?? null), kind);
      else onChoose(choice ?? null);
    },
    [multi, initial],
  );
  function choose(item: string | null) {
    if (!multi) {
      navigated.current = true;
      finish("stay", item);
      return;
    }
    if (item === null) return;
    const previous = draft.current;
    if (!previous.includes(item) && missing.some((o) => o.value === item)) return;
    draft.current = previous.includes(item) ? previous.filter((v) => v !== item) : [...previous, item];
    select(draft.current);
    pick(item);
  }
  useLayoutEffect(() => {
    const box = root.current!;
    const rect = box.getBoundingClientRect();
    box.style.left = Math.max(0, Math.min(at.left, innerWidth - rect.width)) / scale + "px";
    box.style.top = Math.max(0, Math.min(at.bottom, innerHeight - rect.height)) / scale + "px";
    const keys = watchKeys(box);
    watch.current = keys;
    box.querySelector<HTMLElement>(find ? "input" : "[role=listbox]")?.focus({ preventScroll: true });
    return () => keys.stop();
  }, [at, find, scale]);
  useLayoutEffect(() => {
    if (active) document.getElementById(active)?.scrollIntoView?.({ block: "nearest" });
  }, [active]);
  useLayoutEffect(() => {
    const leave = () => finish(multi && !sameValue(initial, draft.current) ? "stay" : "cancel");
    const unregister = editing ? registerCell(leave) : undefined;
    const outside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node) && !watch.current?.composing())
        finish(multi && !sameValue(initial, draft.current) ? "stay" : "cancel");
    };
    document.addEventListener("pointerdown", outside, true);
    return () => {
      unregister?.();
      document.removeEventListener("pointerdown", outside, true);
      if (multi && !sameValue(initial, draft.current)) finish("stay");
    };
  }, [multi, initial, finish, editing]);
  return createPortal(
    <div
      inert={frozen}
      className={s.options}
      ref={root}
      onBlur={(event) => {
        if (editor && !event.currentTarget.contains(event.relatedTarget) && !watch.current?.composing())
          finish(multi && !sameValue(initial, draft.current) ? "stay" : "cancel");
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (watch.current?.composing() || event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (watch.current?.held()) {
          event.preventDefault();
          return;
        }
        if (event.key === "Escape" || event.key === "Tab") {
          event.preventDefault();
          if (event.key === "Tab" && editor)
            finish(event.shiftKey ? "previous" : "next", items[index] ? items[index].value : value);
          else finish("cancel");
          return;
        }
        if (event.key === "Enter") {
          event.preventDefault();
          if (multi || items[index]) finish("stay", items[index]?.value);
          return;
        }
        if (!items.length) return;
        if (multi && event.key === " ") {
          event.preventDefault();
          choose(items[index]!.value);
          return;
        }
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          navigated.current = true;
          pick(items[(index + items.length + (event.key === "ArrowDown" ? 1 : -1)) % items.length]!.value);
        }
      }}
    >
      {find && (
        <input
          role="combobox"
          aria-expanded="true"
          aria-controls={id}
          aria-activedescendant={active}
          aria-label="선택지 찾기"
          value={query}
          onChange={(e) => search(e.target.value)}
        />
      )}
      <div
        role="listbox"
        id={id}
        aria-label={label}
        aria-activedescendant={find ? undefined : active}
        aria-multiselectable={multi || undefined}
        tabIndex={-1}
      >
        {items.map((option, i) => {
          const checked = multi ? option.value !== null && selected.includes(option.value) : option.value === value;
          const unknown = missing.some((o) => o.value === option.value);
          return (
            <div
              role="option"
              key={option.value ?? ""}
              id={id + "-" + i}
              aria-selected={checked}
              aria-disabled={(unknown && !checked) || undefined}
              data-active={index === i || undefined}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                if (!watch.current?.composing()) choose(option.value);
              }}
            >
              {multi && <span aria-hidden="true">{checked ? "☑ " : "☐ "}</span>}
              <span>{visible(option.name)}</span>
              {unknown && <span> 확인 필요</span>}
              {!multi && checked && <span aria-hidden="true"> ✓</span>}
            </div>
          );
        })}
      </div>
    </div>,
    document.body,
  );
}
