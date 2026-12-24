import { type RefObject, useLayoutEffect, useRef, useState } from "react";

/** How often the places are looked at. A press looks once more. */
const LOOK_MS = 100;

/**
 * When a button marked `data-allow` in `box` was last seen somewhere else on the screen, whatever
 * moved it: nothing tells of every such move, so the places are looked at. A move is stamped when
 * it is seen, never earlier.
 */
export function useStillness(box: RefObject<HTMLElement | null>): () => number {
  const places = useRef(new Map<string, DOMRect>());
  const movedAt = useRef(0);
  const [look] = useState(() => () => {
    for (const button of box.current?.querySelectorAll<HTMLElement>("[data-allow]") ?? []) {
      const name = button.dataset.allow!;
      const now = button.getBoundingClientRect();
      const before = places.current.get(name);
      if (before && Math.abs(now.x - before.x) < 1 && Math.abs(now.y - before.y) < 1) continue;
      if (before) movedAt.current = performance.now();
      places.current.set(name, now);
    }
    return movedAt.current;
  });
  useLayoutEffect(() => {
    look();
    const timer = setInterval(look, LOOK_MS);
    return () => clearInterval(timer);
  }, [look]);
  return look;
}
