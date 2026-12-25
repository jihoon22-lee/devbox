import { createContext, type RefObject, useContext, useLayoutEffect, useRef } from "react";
import type { Row, RowMade } from "../../../rpc/gen/rpc";
import { rowKey } from "./useDatabase";

export interface Goal extends RowMade {
  here(): boolean;
}
export const NewTitle = createContext<Goal | undefined>(undefined);

/** Pick before focusing. A virtualized row appears in the DOM only after it is selected. */
export function useNewTitle(
  rows: Row[],
  pick: (selection: { id: string; index: number; key: string }) => void,
  root: RefObject<HTMLDivElement | null>,
) {
  const goal = useContext(NewTitle);
  const handled = useRef<Goal>(undefined);
  useLayoutEffect(() => {
    if (!goal || handled.current === goal || !goal.here()) return;
    const index = rows.findIndex((r) => r.path === goal.path && r.id === goal.id);
    if (index < 0) return;
    handled.current = goal;
    pick({ id: rowKey(rows[index]!), index, key: "title" });
    const box = root.current;
    requestAnimationFrame(() => {
      if (!box?.isConnected || !goal.here()) return;
      const cell = box.querySelector<HTMLElement>(
        `[aria-rowindex="${index + 2}"] [aria-colindex="1"][aria-selected="true"]`,
      );
      cell?.focus({ preventScroll: true });
      cell?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    });
  }, [goal, pick, root, rows]);
}
