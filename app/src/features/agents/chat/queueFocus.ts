import { type RefObject, useCallback, useContext, useLayoutEffect, useRef } from "react";
import { ToComposerContext } from "./toComposer";

const rowsIn = (list: HTMLElement | null) => [...(list?.querySelectorAll<HTMLElement>("[data-instruction]") ?? [])];

/**
 * Where the focus goes from a row or a button in it that goes away: to that row if it is still there, else to the
 * next one, and from the last one to the composer.
 */
export function usePassedFocus(): { list: RefObject<HTMLUListElement | null>; passed(instruction: string): void } {
  const toComposer = useContext(ToComposerContext);
  const list = useRef<HTMLUListElement>(null);
  /** The rows as they were drawn last. */
  const order = useRef<string[]>([]);
  const composer = useRef(toComposer);
  const drawn = useRef(false);
  const passing = useRef(false);
  useLayoutEffect(() => {
    composer.current = toComposer;
    order.current = rowsIn(list.current).map((row) => row.dataset.instruction!);
  });
  useLayoutEffect(() => {
    drawn.current = true;
    return () => {
      drawn.current = false;
    };
  }, []);
  const passed = useCallback((instruction: string) => {
    if (passing.current) return;
    passing.current = true;
    const at = order.current.indexOf(instruction);
    const next = [instruction, ...order.current.slice(at + 1)];
    // After all that goes away with it is gone, and what takes the focus by itself has it.
    queueMicrotask(() => {
      passing.current = false;
      if (!drawn.current || document.activeElement !== document.body) return;
      const rows = rowsIn(list.current);
      const row = next.map((id) => rows.find((each) => each.dataset.instruction === id)).find(Boolean);
      if (row) row.focus();
      else composer.current();
    });
  }, []);
  return { list, passed };
}
