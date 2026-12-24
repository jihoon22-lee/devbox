import { type RefObject, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Dialog, Kbd, useToasts } from "../ui";
import { activePane } from "../workbench/layout";
import { useWorkbench } from "../workbench/store";
import { targetKey } from "../workbench/target";
import s from "./CommandPalette.module.css";
import { type Command, useCommands } from "./commands";
import { afterPaint, reportPalettePaint } from "./paintTrace";
/** A native global-shortcut request; tray, menu and in-app opens carry no trace. */
export type PaletteTrace = { id: number; deferred: boolean };
export function CommandPalette({
  open,
  trace,
  onOpenChange,
}: {
  open: boolean;
  trace?: PaletteTrace;
  onOpenChange: (open: boolean) => void;
}) {
  const commandFocus = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (open) commandFocus.current = null;
  }, [open]);
  useEffect(() => {
    if (open && trace) return afterPaint(() => reportPalettePaint(trace.id, "painted", trace.deferred));
  }, [open, trace]);
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title="명령"
      width={560}
      contentId="devbox-command-palette"
      onCloseAutoFocus={(event) => {
        const target = commandFocus.current;
        commandFocus.current = null;
        if (!target?.isConnected) return;
        const palette = document.getElementById("devbox-command-palette");
        const otherDialogs = Array.from(document.querySelectorAll("[data-dialog-content]")).filter(
          (el) => el !== palette,
        );
        if (otherDialogs.some((dialog) => !dialog.contains(target))) return;
        event.preventDefault();
        target.focus({ preventScroll: true });
      }}
    >
      {open && <PaletteContents commandFocus={commandFocus} onClose={() => onOpenChange(false)} />}
    </Dialog>
  );
}

/** Read from the layout: the palette's own focus changes nothing there. */
function activeKey(): string | undefined {
  const target = activePane(useWorkbench.getState().layout);
  return target && targetKey(target);
}

interface Selection {
  id: string;
  index: number;
  targetId?: string;
  fallbackGroup?: string;
}

function selectionAt(list: Command[], index: number): Selection | undefined {
  const command = list[index];
  if (command) return { id: command.id, index, targetId: command.targetId, fallbackGroup: command.fallbackGroup };
}

// undefined starts a fresh search. null requires the user to choose again.
function selectedIndex(list: Command[], active: Selection | null | undefined) {
  if (!list.length || active === null) return -1;
  if (!active) return 0;
  const match = list.findIndex((command) => command.id === active.id);
  if (match === -1 && active.targetId !== undefined) return -1;
  const index = match === -1 ? Math.min(active.index, list.length - 1) : match;
  const candidate = list[index]!;
  if (candidate.targetId !== active.targetId || candidate.fallbackGroup !== active.fallbackGroup) return -1;
  return index;
}

function PaletteContents({
  commandFocus,
  onClose,
}: {
  commandFocus: RefObject<HTMLElement | null>;
  onClose: () => void;
}) {
  const items = useCommands((state) => state.items);
  const input = useRef<HTMLInputElement>(null);
  const pressed = useRef<Command | null>(null);
  const [query, setQuery] = useState("");
  const [pane] = useState(activeKey);
  const id = useId();
  const needle = query.trim().toLocaleLowerCase();
  const list = useMemo(() => {
    const commands = [...items.values()];
    if (!needle) return commands;
    return commands.filter((c) => c.label.toLocaleLowerCase().includes(needle) || c.id.toLowerCase().includes(needle));
  }, [items, needle]);
  const [active, setActive] = useState<Selection | null | undefined>(() => selectionAt(list, 0));
  const selected = selectedIndex(list, active);
  const activeId = selected >= 0 ? `${id}-${selected}` : undefined;
  useLayoutEffect(() => {
    const command = list[selected];
    if (!command) {
      if (active) setActive(null);
    } else if (active?.id !== command.id || active.index !== selected) {
      setActive(selectionAt(list, selected));
    }
  }, [active, list, selected]);
  useEffect(() => {
    if (activeId) document.getElementById(activeId)?.scrollIntoView?.({ block: "nearest" });
  }, [activeId]);
  function run(index: number) {
    const command = list[index];
    if (!command || useCommands.getState().items.get(command.id) !== command) return;
    if (command.pane && activeKey() !== pane) {
      onClose();
      useToasts.getState().push({ tone: "warn", title: "현재 칸이 바뀌어 실행하지 않았습니다" });
      return;
    }
    const palette = document.getElementById("devbox-command-palette");
    let focused: HTMLElement | null = null;
    const capture = (event: FocusEvent) => {
      if (event.target instanceof HTMLElement && !palette?.contains(event.target)) focused = event.target;
    };
    document.addEventListener("focusin", capture, true);
    try {
      onClose();
      command.run();
    } finally {
      document.removeEventListener("focusin", capture, true);
    }
    commandFocus.current = focused;
  }
  return (
    <>
      <input
        ref={input}
        role="combobox"
        aria-expanded="true"
        aria-controls={id}
        aria-activedescendant={activeId}
        aria-autocomplete="list"
        aria-label="명령 검색"
        value={query}
        placeholder="명령 이름을 입력하세요"
        className={s.input}
        onChange={(event) => {
          setQuery(event.target.value);
          setActive(undefined);
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            if (!list.length) return;
            const next = event.key === "ArrowDown" ? selected + 1 : selected - 1;
            setActive(selectionAt(list, Math.max(0, Math.min(list.length - 1, next))));
          }
          if (event.key === "Enter") {
            event.preventDefault();
            run(selected);
          }
        }}
      />
      <div
        id={id}
        role="listbox"
        aria-label="명령"
        className={s.list}
        onMouseDown={(event) => {
          // Keep keyboard focus on the combobox even if a different row moves under the pointer.
          event.preventDefault();
          input.current?.focus({ preventScroll: true });
        }}
        onPointerCancel={() => {
          pressed.current = null;
        }}
      >
        {list.map((command, index) => (
          <div
            id={`${id}-${index}`}
            key={command.id}
            role="option"
            aria-selected={index === selected}
            tabIndex={-1}
            className={s.option}
            onMouseMove={(event) => {
              if (event.buttons && command.targetId !== undefined && pressed.current?.targetId !== command.targetId)
                return;
              if (index !== selected) setActive(selectionAt(list, index));
            }}
            onPointerDown={(event) => {
              pressed.current = event.button === 0 ? command : null;
            }}
            onClick={(event) => {
              const start = pressed.current;
              pressed.current = null;
              // A project switch can reuse the same DOM node and label. Non-pointer activation has no press.
              if (
                event.detail > 0 &&
                (start?.id !== command.id ||
                  start.targetId !== command.targetId ||
                  start.label !== command.label ||
                  start.run !== command.run)
              )
                return;
              run(index);
            }}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
              if (event.key === "Enter") {
                event.preventDefault();
                if (index === selected) run(selected);
              }
            }}
          >
            <span>{command.label}</span>
            {command.keys && <Kbd keys={command.keys} />}
          </div>
        ))}
      </div>
      {!list.length && <p role="status">일치하는 명령이 없습니다</p>}
    </>
  );
}
