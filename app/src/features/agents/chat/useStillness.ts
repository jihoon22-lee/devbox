import { type RefObject, useLayoutEffect, useRef, useState } from "react";
import { usePageVisible } from "../../../shell/visibility";

/** How often the buttons are looked at. A press looks once more. */
const LOOK_MS = 100;

/**
 * Since when a button marked `data-allow` in `box` has stood where the user sees it. Nothing tells of
 * every move or of what covers a button, so the places are looked at, while the window shows. A change
 * is stamped when it is seen, never earlier.
 */
export function useStillness(box: RefObject<HTMLElement | null>) {
  const places = useRef(new Map<string, { at: DOMRect; shows: boolean }>());
  const changedAt = useRef(0);
  const visible = usePageVisible();
  const away = useRef(false);
  const [still] = useState(() => {
    let undrawn = false;
    let frame = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stamp = () => {
      changedAt.current = performance.now();
    };
    const look = () => {
      for (const button of box.current?.querySelectorAll<HTMLElement>("[data-allow]") ?? []) {
        const name = button.dataset.allow!;
        const now = button.getBoundingClientRect();
        // Under the edge of the list, a dialog or a menu the place is the same and nothing shows.
        const shows = button.contains(document.elementFromPoint(now.x + now.width / 2, now.y + now.height / 2));
        const before = places.current.get(name);
        const moved = !!before && (Math.abs(now.x - before.at.x) >= 1 || Math.abs(now.y - before.at.y) >= 1);
        if (moved || (before && shows && !before.shows)) stamp();
        places.current.set(name, { at: before && !moved ? before.at : now, shows });
      }
    };
    const stop = () => {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    };
    return {
      look,
      stop,
      /** Counts again from the first frame after this: until then a press was aimed at what stood there before. */
      again() {
        stop();
        undrawn = true;
        frame = requestAnimationFrame(() => {
          timer = setTimeout(() => {
            undrawn = false;
            stamp();
          });
        });
      },
      /** `undefined`: the button cannot be seen, or has not been drawn yet. */
      since(name: string): number | undefined {
        look();
        // Nobody sees a button while the window is away.
        return !away.current && !undrawn && places.current.get(name)?.shows ? changedAt.current : undefined;
      },
    };
  });
  useLayoutEffect(() => still.stop, [still]);
  useLayoutEffect(() => {
    if (!visible) {
      away.current = true;
      return;
    }
    // Nobody saw what stood here while the window was away.
    if (away.current) still.again();
    away.current = false;
    still.look();
    const timer = setInterval(still.look, LOOK_MS);
    return () => clearInterval(timer);
  }, [visible, still]);
  return still;
}
