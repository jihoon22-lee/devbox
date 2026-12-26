import { useVirtualizer } from "@tanstack/react-virtual";
import { type ReactNode, type RefObject, useCallback, useLayoutEffect, useRef } from "react";
import s from "./VirtualList.module.css";

/**
 * The places in the longest part of `places` that only rises. The rows there kept their order: the others moved past
 * them. Where either of two may have moved it is the one that is further up now.
 */
function unmoved(places: number[]): Set<number> {
  /** By length, where the rising part of that length begins that leaves the most room before it. */
  const starts: number[] = [];
  const next: (number | undefined)[] = [];
  for (let at = places.length - 1; at >= 0; at--) {
    let low = 0;
    for (let high = starts.length; low < high; ) {
      const middle = (low + high) >> 1;
      if (places[starts[middle]!]! > places[at]!) low = middle + 1;
      else high = middle;
    }
    next[at] = starts[low - 1];
    starts[low] = at;
  }
  const kept = new Set<number>();
  for (let at = starts.at(-1); at !== undefined; at = next[at]) kept.add(places[at]!);
  return kept;
}

export function VirtualList<T>({
  items,
  renderItem,
  follow = false,
  onAtBottomChange,
  label = "목록",
  rowHeight = 24,
  startAt,
  onTopChange,
  visible,
  itemKey,
}: {
  items: T[];
  renderItem: (item: T, index: number) => ReactNode;
  follow?: boolean;
  onAtBottomChange?: (atBottom: boolean) => void;
  label?: string;
  rowHeight?: number;
  /** Each new object puts this row at the top. Not used while `follow` is on. */
  startAt?: { index: number };
  /** Called when a scroll changes the row at the top. */
  onTopChange?: (index: number) => void;
  /** Kept at the first and last row on screen now, without the ones drawn ahead. */
  visible?: RefObject<{ start: number; end: number } | null>;
  /** For a list whose rows move: a row then keeps its element, with the focus and the open menu on it. */
  itemKey?: (item: T) => string;
}) {
  const parent = useRef<HTMLDivElement>(null);
  // The virtualizer measures every row again when this function changes.
  const getItemKey = useCallback((index: number) => itemKey!(items[index]!), [items, itemKey]);
  const virtual = useVirtualizer({
    count: items.length,
    getScrollElement: () => parent.current,
    estimateSize: () => rowHeight,
    overscan: 8,
    initialRect: { width: 800, height: 320 },
    ...(itemKey ? { getItemKey } : {}),
  });
  useLayoutEffect(() => {
    if (follow && items.length) virtual.scrollToIndex(items.length - 1, { align: "end" });
  }, [follow, items, virtual]);
  const drawn = useRef(items);
  useLayoutEffect(() => {
    const before = drawn.current;
    drawn.current = items;
    const el = parent.current!;
    // At the very top the reader sees what comes.
    if (!itemKey || follow || before === items || el.scrollTop <= 0) return;
    const places = new Map(items.map((item, index) => [itemKey(item), index]));
    const after = before.map((item) => places.get(itemKey(item)));
    const kept = unmoved(after.filter((place) => place !== undefined));
    // The first row on screen that is still there and was not moved itself.
    for (let index = Math.floor((el.scrollTop + 1) / rowHeight); index < before.length; index++) {
      const now = after[index];
      if (now === undefined || !kept.has(now)) continue;
      if (now !== index) el.scrollTop += (now - index) * rowHeight;
      return;
    }
  }, [items, itemKey, follow, rowHeight]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only a new `startAt` moves the list.
  useLayoutEffect(() => {
    if (startAt && !follow && items.length) virtual.scrollToIndex(startAt.index, { align: "start" });
  }, [startAt]);
  useLayoutEffect(() => {
    const range = virtual.range;
    if (visible) visible.current = range && { start: range.startIndex, end: range.endIndex };
  });
  const top = useRef(-1);
  return (
    <div
      ref={parent}
      role="log"
      aria-label={label}
      aria-live="off"
      tabIndex={0}
      className={s.viewport}
      onScroll={(event) => {
        const el = event.currentTarget;
        // A scaled display leaves the offset a fraction short of the row.
        const index = Math.floor((el.scrollTop + 1) / rowHeight);
        if (index !== top.current) onTopChange?.((top.current = index));
        onAtBottomChange?.(el.scrollHeight - el.scrollTop - el.clientHeight <= rowHeight);
      }}
    >
      <div className={s.content} style={{ height: virtual.getTotalSize() }}>
        {virtual.getVirtualItems().map((row) => (
          <div key={row.key} className={s.row} style={{ height: row.size, transform: `translateY(${row.start}px)` }}>
            {renderItem(items[row.index]!, row.index)}
          </div>
        ))}
      </div>
    </div>
  );
}
