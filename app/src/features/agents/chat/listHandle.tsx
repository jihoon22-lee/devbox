import { createContext, type ReactNode, useContext, useLayoutEffect, useMemo, useRef } from "react";

/** What the rows and the neighbours of the list ask of it. */
export interface ListHandle {
  /**
   * Reads the row and brings it on screen. `box` also gives its box the focus, unless the user moved
   * the focus meanwhile. False: there is no such row.
   */
  jump(position: number, to: "row" | "box"): Promise<boolean>;
  /** Goes to the end and follows it. */
  toEnd(): void;
}

const none: ListHandle = { jump: () => Promise.resolve(false), toEnd: () => {} };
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
        jump: (position: number, to: "row" | "box") => list.current.jump(position, to),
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
