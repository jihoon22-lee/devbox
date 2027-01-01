import { ChevronDown, ChevronRight } from "lucide-react";
import { type RefObject, useLayoutEffect, useMemo, useReducer, useRef } from "react";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import type { ListScroll } from "./listScroll";
import { positionOf } from "./rowPlace";
import { groupTools, rememberGroup, type ToolGroup } from "./toolGroups";
import type { SelectedRows } from "./useSelectedRows";

export function ToolHeading({ group, toggle }: { group: ToolGroup; toggle: (group: ToolGroup) => void }) {
  const Chevron = group.expanded ? ChevronDown : ChevronRight;
  return (
    <div className={s.line}>
      <button
        type="button"
        className={s.head}
        data-tool-group=""
        data-selectable={group.expanded ? undefined : true}
        style={{ userSelect: group.expanded ? "none" : undefined }}
        aria-expanded={group.expanded}
        onClick={() => toggle(group)}
      >
        <Chevron size={14} aria-hidden="true" />
        <span style={{ flex: "1 1 auto", whiteSpace: "normal", overflowWrap: "anywhere" }}>{group.label}</span>
      </button>
    </div>
  );
}

export function useToolGroups(
  feed: Feed,
  positions: readonly number[],
  open: readonly number[],
  opened: Map<string, unknown>,
  scroll: ListScroll,
  box: RefObject<HTMLElement | null>,
  selected: SelectedRows,
) {
  const [revision, update] = useReducer((n: number) => n + 1, 0);
  // Changing the outcome of a finished call need not change the feed's positions or open rows.
  // A streamed answer still updates only the row that owns its text.
  useLayoutEffect(() => {
    const off: (() => void)[] = [];
    for (const position of positions) {
      const kind = feed.row(position)?.body.kind;
      if (kind !== "command" && kind !== "tool" && kind !== "files") continue;
      off.push(
        feed.subscribe(position, () => {
          if (!feed.row(position)?.open) update();
        }),
      );
    }
    return () => {
      for (const stop of off) stop();
    };
  }, [feed, positions]);
  const destination = scroll.destination;
  const previous = useRef<ReadonlyMap<number, string>>(new Map());
  const result = useMemo(() => {
    // A turn settling and a reader opening a group both change what can be folded.
    void open;
    void revision;
    const protect = new Set<number>();
    if (destination !== undefined) protect.add(destination);
    const list = box.current;
    if (list) {
      const active = document.activeElement;
      const focused =
        active && list.contains(active) && !active.closest("[data-tool-group]") ? positionOf(active) : undefined;
      if (focused !== undefined) protect.add(focused);
      // Preserve selected text between the endpoints, including virtualized rows. A summary
      // that was already folded is selected as its heading, never as hidden output.
      const ends = selected.ends.current;
      if (ends.length) {
        const first = Math.min(...ends);
        const last = Math.max(...ends);
        for (const at of positions) if (at >= first && at <= last && !previous.current.has(at)) protect.add(at);
      }
    }
    const items = positions.map((position) => feed.row(position)!).filter(Boolean);
    return groupTools(items, opened, protect, scroll.readingAt);
  }, [feed, positions, open, opened, revision, destination, box, selected, scroll]);
  useLayoutEffect(() => {
    previous.current = result.folded;
    // A jump or a selection can reveal a row too. Keep it revealed when the next page arrives.
    for (const group of result.groups.values()) if (group.expanded) rememberGroup(opened, group, true);
  }, [result, opened]);
  const toggle = (group: ToolGroup) => {
    rememberGroup(opened, group, !group.expanded);
    update();
  };
  return { ...result, toggle };
}
