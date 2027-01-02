import { useState } from "react";
import { Button } from "../ui";
import s from "./rowOrder.module.css";

type Group<T> = { key: string; label: string; items: T[] };

/** Only the order belongs to the view. Every value, including the target of an action, comes from this update. */
export function useGroupedOrder<T>(incoming: Group<T>[], id: (row: T) => string, scope: string, selected?: string) {
  const [order, setOrder] = useState<{ scope: string; groups: Group<string>[] }>();
  const held = order?.scope === scope ? order.groups : undefined;
  // Changing a filter asks for a different list. Returning to it must not restore an old order.
  if (order && !held) setOrder(undefined);
  const snapshot = (groups: Group<T>[]) => ({
    scope,
    groups: groups.map(({ key, label, items }) => ({ key, label, items: items.map(id) })),
  });
  let groups = incoming;
  let added = 0;
  if (held) {
    const live = new Map<string, T>();
    for (const group of incoming) for (const row of group.items) live.set(id(row), row);
    let changed = false;
    groups = [];
    for (const group of held) {
      const items: T[] = [];
      for (const key of group.items) {
        const row = live.get(key);
        if (row === undefined) {
          changed = true;
          continue;
        }
        items.push(row);
        live.delete(key);
      }
      if (items.length) groups.push({ ...group, items });
    }
    // A shortcut or a new task can select a later arrival, even before it reaches the list.
    // Append only that task in its section and keep the order of all existing rows.
    if (selected && live.has(selected)) {
      const source = incoming.find((group) => group.items.some((row) => id(row) === selected))!;
      const section = groups.find((group) => group.key === source.key);
      const row = live.get(selected)!;
      if (section) section.items.push(row);
      else groups.push({ ...source, items: [row] });
      live.delete(selected);
      changed = true;
    }
    // A row that disappears and comes back is a new arrival, even if its key is unchanged.
    if (changed) setOrder(snapshot(groups));
    added = live.size;
  }
  const hold = () => {
    if (!held && incoming.length) setOrder(snapshot(incoming));
  };
  // Capture before a menu moves focus into its portal, or a press opens a confirmation.
  const handlers = {
    onPointerDownCapture: hold,
    onFocusCapture: hold,
    onKeyDownCapture: hold,
    onContextMenuCapture: hold,
    onClickCapture: hold,
  };
  const controls = (incoming.length > 0 || held) && (
    <div className={s.order}>
      <span role="status">{held ? (added ? `새 항목 ${added}개` : "순서 고정 중") : "자동 정렬 중"}</span>
      <Button
        size="sm"
        title="순서를 고정해도 표시된 값은 계속 갱신됩니다."
        onMouseDown={(event) => event.preventDefault()}
        onClick={held ? () => setOrder(undefined) : hold}
      >
        {held ? "정렬 재개" : "순서 고정"}
      </Button>
    </div>
  );
  return { groups, handlers, controls, hold };
}

export function useRowOrder<T>(items: T[], id: (row: T) => string, scope = "") {
  const { groups, handlers, controls } = useGroupedOrder(
    items.length ? [{ key: "", label: "", items }] : [],
    id,
    scope,
  );
  return { rows: groups[0]?.items ?? [], handlers, controls };
}
