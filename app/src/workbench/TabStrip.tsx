import { Columns2, Plus, Rows2, SquareDashed, X } from "lucide-react";
import { type MouseEvent, memo, useEffect, useRef, useState } from "react";
import { useInterestItems } from "../features/pins/Interests";
import { IconButton, Tooltip } from "../ui";
import { useContextMenu } from "./ContextMenu";
import { beginDrag } from "./drag";
import type { PaneKinds } from "./kinds";
import { type Label, tabTitles } from "./labels";
import { activateTab, keepTab, type Tab, targetsIn } from "./layout";
import { splitPane, tabMenu } from "./menus";
import { closeTargets, newTab, requestFocus } from "./open";
import { changeLayout, useWorkbench } from "./store";
import { targetKey } from "./target";
import s from "./workbench.module.css";

/** A press that must not take the focus from the pane the user is in. */
const stay = (event: MouseEvent) => event.preventDefault();

export interface TabSet {
  tabs: Tab[];
  kinds: PaneKinds;
  labels: Map<string, Label>;
  /** The element IDs of a tab's button and of the panel below. */
  ids: { tab: (id: string) => string; panel: string };
}

/** The buttons and their menu keep the same data while the user moves between tabs. */
function useTabs({ tabs, kinds, labels, ids }: TabSet) {
  const interest = useInterestItems();
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const targets = tabs.map((tab) => targetsIn(tab.root));
  const names = tabTitles(tabs, labels);
  const menu = useContextMenu(
    (id) => tabMenu(id, kinds, interest),
    (id) => buttons.current.get(id),
  );
  const close = (index: number, byKey = false) => {
    void closeTargets(targets[index]!.map(targetKey)).then((closed) => {
      // The tab that is active now is in the row already, so its button can take the focus.
      if (closed && byKey) buttons.current.get(useWorkbench.getState().layout.active ?? "")?.focus();
    });
  };
  return { buttons, tabs, targets, names, menu, close, kinds, labels, ids };
}

type Row = ReturnType<typeof useTabs>;

export function TabStrip(props: TabSet) {
  const row = useTabs(props);
  return <ActiveStrip row={row} />;
}

function ActiveStrip({ row }: { row: Row }) {
  const { buttons, tabs, names, kinds, menu } = row;
  const active = useWorkbench((state) => state.layout.active);
  const [cursor, setCursor] = useState<string>();
  const reached = tabs.some((tab) => tab.id === cursor) ? cursor : active;

  const current = tabs.find((tab) => tab.id === active)?.focused;

  // Also when the name of the active tab grows, which can push its end out of the row.
  const name = names[tabs.findIndex((tab) => tab.id === active)];
  // biome-ignore lint/correctness/useExhaustiveDependencies: a longer name is a trigger too.
  useEffect(() => {
    buttons.current.get(active ?? "")?.parentElement?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [active, name, buttons]);
  return (
    <div className={s.bar} data-drop-tabs="" data-region="tabs">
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
        {tabs.map((tab, index) => (
          <TabButton
            key={tab.id}
            row={row}
            index={index}
            selected={tab.id === active}
            reached={tab.id === reached}
            setCursor={setCursor}
          />
        ))}
      </div>
      <div className={s.actions}>
        <IconButton label="새 탭" icon={<Plus size={14} />} onClick={newTab} />
        <IconButton
          label="오른쪽 분할"
          icon={<Columns2 size={14} />}
          disabled={!current}
          onMouseDown={stay}
          onClick={() => current && splitPane(current, "right", kinds)}
        />
        <IconButton
          label="아래 분할"
          icon={<Rows2 size={14} />}
          disabled={!current}
          onMouseDown={stay}
          onClick={() => current && splitPane(current, "down", kinds)}
        />
      </div>
      {menu.element}
    </div>
  );
}

/** A switch or a cursor step changes just the buttons it leaves and reaches. */
const TabButton = memo(function TabButton({
  row,
  index,
  selected,
  reached,
  setCursor,
}: {
  row: Row;
  index: number;
  selected: boolean;
  reached: boolean;
  setCursor(id: string): void;
}) {
  const { buttons, tabs, targets, names, menu, close, kinds, labels, ids } = row;
  const tab = tabs[index]!;
  const move = (index: number) => {
    const next = tabs[index]!.id;
    setCursor(next);
    buttons.current.get(next)?.focus();
  };

  const name = names[index]!;
  const mark = targets[index]!.map((target) => labels.get(targetKey(target))?.mark).find(Boolean);
  const button = (
    <button
      type="button"
      role="tab"
      id={ids.tab(tab.id)}
      aria-selected={selected}
      aria-controls={selected ? ids.panel : undefined}
      aria-label={tab.pinned ? [name, mark].filter(Boolean).join(", ") : undefined}
      tabIndex={reached ? 0 : -1}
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
      onPointerDown={(event) => beginDrag(event, { tab: tab.id })}
      onKeyDown={(event) => {
        if (menu.onKeyDown(tab.id, event)) return;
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
      className={s.tab}
      data-active={selected || undefined}
      data-preview={tab.preview || undefined}
      onMouseDown={(event) => {
        // Also keeps the middle button from starting to scroll.
        if (event.button === 1) stay(event);
      }}
      onContextMenu={(event) => menu.onContextMenu(tab.id, event)}
      onAuxClick={(event) => {
        if (event.button !== 1 || tab.pinned) return;
        event.preventDefault();
        close(index);
      }}
    >
      {/* One element either way, so pinning keeps the button and its focus. */}
      <Tooltip content={tab.pinned ? name : undefined}>{button}</Tooltip>
      {!tab.pinned && (
        <button
          type="button"
          className={s.close}
          aria-label={`${name} 닫기`}
          onMouseDown={stay}
          // A click without a pointer press came from the keyboard.
          onClick={(event) => close(index, event.detail === 0 && document.activeElement === event.currentTarget)}
        >
          <X size={12} aria-hidden="true" />
        </button>
      )}
    </div>
  );
});
