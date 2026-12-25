import { createContext, type ReactNode, useContext, useLayoutEffect, useMemo, useRef } from "react";

/**
 * Where a jump leads to: a row, also with the focus on its box, or the answers of its request with the focus on
 * them, as far as its head can stay in view.
 */
export type JumpTo = "row" | "box" | "answers";

/** What the rows and the neighbours of the list ask of it. */
export interface ListHandle {
  /**
   * Reads the row and brings it on screen. The focus stays if the user moved it meanwhile. False: there is no
   * such row.
   */
  jump(position: number, to: JumpTo): Promise<boolean>;
  /** Whether the head of the row is in view, and all that is under it. */
  sees(position: number): "none" | "head" | "all";
  /** Goes to the end and follows it. */
  toEnd(): void;
}

const none: ListHandle = { jump: () => Promise.resolve(false), sees: () => "none", toEnd: () => {} };
const ListContext = createContext<{ handle: ListHandle; list: { current: ListHandle } }>({
  handle: none,
  list: { current: none },
});

/** Around a list and its neighbours. */
export function ListProvider({ children }: { children: ReactNode }) {
  const list = useRef(none);
  const value = useMemo(
    () => ({
      list,
      handle: {
        jump: (position: number, to: JumpTo) => list.current.jump(position, to),
        sees: (position: number) => list.current.sees(position),
        toEnd: () => list.current.toEnd(),
      },
    }),
    [],
  );
  return <ListContext.Provider value={value}>{children}</ListContext.Provider>;
}

export const useList = (): ListHandle => useContext(ListContext).handle;

/** For the list itself. */
export function useAsList(handle: ListHandle) {
  const { list } = useContext(ListContext);
  useLayoutEffect(() => {
    list.current = handle;
    return () => {
      list.current = none;
    };
  }, [list, handle]);
}
