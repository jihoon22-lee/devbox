import { Plus, SquareDashed, X } from "lucide-react";
import { type MouseEvent, useEffect, useRef, useState } from "react";
import { IconButton, Tooltip } from "../ui";
import type { PaneKinds } from "./kinds";
import { type Label, tabNames } from "./labels";
import { activateTab, keepTab, type Tab, targetsIn } from "./layout";
import { closeTargets, newTab, requestFocus } from "./open";
import { changeLayout, useWorkbench } from "./store";
import { targetKey } from "./target";
import s from "./workbench.module.css";

/** A press that must not take the focus from the pane the user is in. */
const stay = (event: MouseEvent) => event.preventDefault();

export function TabStrip({
  tabs,
  active,
  kinds,
  labels,
  ids,
}: {
  tabs: Tab[];
  active?: string;
  kinds: PaneKinds;
  labels: Map<string, Label>;
  /** The element IDs of a tab's button and of the panel below. */
  ids: { tab: (id: string) => string; panel: string };
}) {
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const [cursor, setCursor] = useState<string>();
  const reached = tabs.some((tab) => tab.id === cursor) ? cursor : active;

  const targets = tabs.map((tab) => targetsIn(tab.root));
  const of = (index: number) => labels.get(targetKey(targets[index]![0]!))!;
  const names = tabNames(tabs.map((_, index) => of(index)));

  // Also when the name of the active tab grows, which can push its end out of the row.
  const index = tabs.findIndex((tab) => tab.id === active);
  const shown = index < 0 ? "" : `${active} ${names[index]} ${targets[index]!.length}`;
  useEffect(() => {
    const id = shown.split(" ")[0]!;
    buttons.current.get(id)?.parentElement?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [shown]);
  const close = (index: number, byKey = false) => {
    void closeTargets(targets[index]!.map(targetKey)).then((closed) => {
      // The tab that is active now is in the row already, so its button can take the focus.
      if (closed && byKey) buttons.current.get(useWorkbench.getState().layout.active ?? "")?.focus();
    });
  };
  const move = (index: number) => {
    const next = tabs[index]!.id;
    setCursor(next);
    buttons.current.get(next)?.focus();
  };

  return (
    <div className={s.bar}>
      <div
        role="tablist"
        aria-label="열린 탭"
        className={s.list}
        onBlur={(event) => {
          // Coming back with Tab starts at the active tab again.
          if (!event.currentTarget.contains(event.relatedTarget)) setCursor(undefined);
        }}
        onWheel={(event) => {
          event.currentTarget.scrollLeft += event.deltaY;
        }}
      >
        {tabs.map((tab, index) => {
          const more = targets[index]!.length - 1;
          const name = more ? `${names[index]} +${more}` : names[index]!;
          const mark = targets[index]!.map((target) => labels.get(targetKey(target))?.mark).find(Boolean);
          const button = (
            <button
              type="button"
              role="tab"
              id={ids.tab(tab.id)}
              aria-selected={tab.id === active}
              aria-controls={tab.id === active ? ids.panel : undefined}
              aria-label={tab.pinned ? [name, mark].filter(Boolean).join(", ") : undefined}
              tabIndex={tab.id === reached ? 0 : -1}
              data-tab-id={tab.id}
              ref={(node) => {
                if (node) buttons.current.set(tab.id, node);
                else buttons.current.delete(tab.id);
              }}
              onClick={() => {
                changeLayout((layout) => activateTab(layout, tab.id));
                const now = useWorkbench.getState().layout.tabs.find((other) => other.id === tab.id);
                if (now) requestFocus(now.focused);
              }}
              onDoubleClick={() => changeLayout((layout) => keepTab(layout, tab.id))}
              onKeyDown={(event) => {
                const count = tabs.length;
                const next =
                  event.key === "Home"
                    ? 0
                    : event.key === "End"
                      ? count - 1
                      : event.key === "ArrowRight"
                        ? (index + 1) % count
                        : event.key === "ArrowLeft"
                          ? (index - 1 + count) % count
                          : undefined;
                if (next === undefined && event.key !== "Delete") return;
                event.preventDefault();
                if (next === undefined) close(index, true);
                else move(next);
              }}
            >
              <span className={s.icon} aria-hidden="true">
                {kinds[targets[index]![0]!.kind]?.icon ?? <SquareDashed size={14} />}
              </span>
              {!tab.pinned && <span className={s.title}>{name}</span>}
              {mark && <span role="img" aria-label={mark} className={s.mark} />}
            </button>
          );
          return (
            <div
              key={tab.id}
              className={s.tab}
              data-active={tab.id === active || undefined}
              data-preview={tab.preview || undefined}
              onMouseDown={(event) => {
                // Also keeps the middle button from starting to scroll.
                if (event.button === 1) stay(event);
              }}
              onAuxClick={(event) => {
                if (event.button !== 1 || tab.pinned) return;
                event.preventDefault();
                close(index);
              }}
            >
              {tab.pinned ? <Tooltip content={name}>{button}</Tooltip> : button}
              {!tab.pinned && (
                <button
                  type="button"
                  className={s.close}
                  aria-label={`${name} 닫기`}
                  onMouseDown={stay}
                  // A click without a pointer press came from the keyboard.
                  onClick={(event) =>
                    close(index, event.detail === 0 && document.activeElement === event.currentTarget)
                  }
                >
                  <X size={12} aria-hidden="true" />
                </button>
              )}
            </div>
          );
        })}
      </div>
      <div className={s.actions}>
        <IconButton label="새 탭" icon={<Plus size={14} />} onClick={newTab} />
      </div>
    </div>
  );
}
