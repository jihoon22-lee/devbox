import { type ReactNode, useEffect, useRef, useState } from "react";
import s from "./SelectionMenu.module.css";

export function SelectionMenu({
  children,
  getSelection,
  items,
  tabIndex = 0,
  menuKey = true,
  label,
  className,
  dataKeyscope,
}: {
  children: ReactNode;
  getSelection: (element: HTMLElement) => string;
  items: { label: string; onSelect: (text: string) => void }[];
  tabIndex?: number;
  /** The edit view of a note owns the menu key for its block actions. */
  menuKey?: boolean;
  label: string;
  className?: string;
  dataKeyscope?: string;
}) {
  const [selection, setSelection] = useState<{ text: string; x: number; y: number; items: typeof items } | null>(null);
  const composing = useRef(false);
  const host = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const previousFocus = useRef<HTMLElement | null>(null);
  const close = (restore: boolean) => {
    setSelection(null);
    if (restore) (previousFocus.current?.isConnected ? previousFocus.current : host.current)?.focus();
  };
  useEffect(() => {
    if (!selection) return;
    menu.current?.querySelector<HTMLElement>("[role=menuitem]")?.focus();
    const dismiss = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node)) setSelection(null);
    };
    const blur = () => setSelection(null);
    document.addEventListener("pointerdown", dismiss);
    window.addEventListener("blur", blur);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      window.removeEventListener("blur", blur);
    };
  }, [selection]);
  const move = (key: string) => {
    const buttons = [...(menu.current?.querySelectorAll<HTMLElement>("[role=menuitem]") ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLElement);
    const next = key === "Home" ? 0 : key === "End" ? -1 : at + (key === "ArrowDown" ? 1 : -1);
    buttons.at(next % buttons.length)?.focus();
  };
  const open = (event: { preventDefault(): void; stopPropagation(): void }, x: number, y: number) => {
    if (composing.current) return;
    const text = host.current ? getSelection(host.current) : "";
    if (!text) return;
    event.preventDefault();
    event.stopPropagation();
    previousFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : host.current;
    const scale = Number(document.documentElement.style.zoom) || 1;
    setSelection({
      text,
      items,
      x: Math.max(0, Math.min(x / scale, window.innerWidth / scale - 220)),
      y: Math.max(0, Math.min(y / scale, window.innerHeight / scale - 8 - items.length * 40)),
    });
  };
  return (
    <div
      ref={host}
      role="group"
      aria-label={label}
      tabIndex={tabIndex}
      className={className}
      data-keyscope={dataKeyscope}
      onCompositionStartCapture={() => {
        composing.current = true;
      }}
      onCompositionEndCapture={() => {
        composing.current = false;
      }}
      onContextMenu={(event) => open(event, event.clientX, event.clientY)}
      onKeyDownCapture={(event) => {
        if (event.nativeEvent.isComposing || composing.current) return;
        if (selection) {
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            close(true);
          } else if (event.key === "Tab") close(false);
          else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) {
            event.preventDefault();
            move(event.key);
          }
        } else if (menuKey && (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))) {
          const rect = event.currentTarget.getBoundingClientRect();
          open(event, rect.left, rect.top);
        }
      }}
    >
      {children}
      {selection && (
        <div
          ref={menu}
          role="menu"
          aria-label="선택 작업"
          className={s.menu}
          style={{ left: selection.x, top: selection.y }}
        >
          {selection.items.map((item) => (
            <button
              key={item.label}
              tabIndex={-1}
              role="menuitem"
              type="button"
              onClick={() => {
                const text = selection.text;
                close(true);
                item.onSelect(text);
              }}
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
