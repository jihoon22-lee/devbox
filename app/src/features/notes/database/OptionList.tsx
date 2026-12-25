import { type ReactNode, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Field } from "../../../rpc/gen/rpc";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import s from "./database.module.css";

interface Props {
  label: string;
  field: Field;
  value: string | null;
  at: DOMRect;
  onChoose(value: string | null): void;
  onClose(): void;
}

export function OptionList({ label, field, value, at, onChoose, onClose }: Props): ReactNode {
  const root = useRef<HTMLDivElement>(null);
  const id = useId();
  const [query, search] = useState("");
  const [chosen, pick] = useState(value);
  const composing = useRef(false);
  const options = [...(field.options ?? []), { name: "미지정", value: null }];
  const items = options.filter((o) => visible(o.name).toLowerCase().includes(query.toLowerCase()));
  const index = Math.max(
    0,
    items.findIndex((o) => o.value === chosen),
  );
  const active = items.length ? id + "-" + index : undefined;
  // A refresh must not remove a focused search field during composition.
  const [find] = useState(options.length > 8);
  const scale = Number(document.documentElement.style.zoom) || 1;
  useLayoutEffect(() => {
    const box = root.current!;
    const rect = box.getBoundingClientRect();
    box.style.left = Math.max(0, Math.min(at.left, innerWidth - rect.width)) / scale + "px";
    box.style.top = Math.max(0, Math.min(at.bottom, innerHeight - rect.height)) / scale + "px";
    box.querySelector<HTMLElement>(find ? "input" : "[role=listbox]")?.focus({ preventScroll: true });
  }, [at, find, scale]);
  useLayoutEffect(() => {
    if (active) document.getElementById(active)?.scrollIntoView?.({ block: "nearest" });
  }, [active]);
  useLayoutEffect(() => {
    const outside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node) && !composing.current) onClose();
    };
    document.addEventListener("pointerdown", outside, true);
    return () => document.removeEventListener("pointerdown", outside, true);
  }, [onClose]);
  return createPortal(
    <div
      className={s.options}
      ref={root}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (composing.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === "Escape" || event.key === "Tab") {
          event.preventDefault();
          onClose();
          return;
        }
        if (!items.length) return;
        if (event.key === "Enter") {
          event.preventDefault();
          onChoose(items[index]!.value);
          return;
        }
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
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
      <div role="listbox" id={id} aria-label={label} aria-activedescendant={find ? undefined : active} tabIndex={-1}>
        {items.map((option, i) => (
          <div
            role="option"
            key={option.value ?? ""}
            id={id + "-" + i}
            aria-selected={option.value === value}
            data-active={index === i || undefined}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              if (!composing.current) onChoose(option.value);
            }}
          >
            {visible(option.name)}
            {option.value === value && <span aria-hidden="true"> ✓</span>}
          </div>
        ))}
      </div>
    </div>,
    document.body,
  );
}
