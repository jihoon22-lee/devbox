import { type RefObject, useLayoutEffect, useRef, useState } from "react";

/**
 * Whether the user could see all that is asked. A low pane makes `area` a box that scrolls: then its end has to have
 * been in view, and again after another height or more content hid something anew.
 */
export function useSeenEnd(area: RefObject<HTMLElement | null>) {
  /** How much the box hid when its end was in view, or the least since. Nothing before that. */
  const passed = useRef<number>(undefined);
  const [now, setNow] = useState({ scrolls: false, seen: true });
  const [look] = useState(() => (): boolean => {
    const el = area.current;
    if (!el) return false;
    // Elsewhere the list shows it in its full height.
    const hidden = getComputedStyle(el).overflowY === "visible" ? 0 : el.scrollHeight - el.clientHeight;
    const before = passed.current;
    if (hidden - el.scrollTop <= 1) passed.current = hidden;
    else if (before !== undefined) passed.current = hidden > before + 1 ? undefined : Math.min(hidden, before);
    const scrolls = hidden > 1;
    const seen = passed.current !== undefined;
    setNow((was) => (was.scrolls === scrolls && was.seen === seen ? was : { scrolls, seen }));
    return seen;
  });
  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    look();
    const sizes = new ResizeObserver(look);
    for (const each of [el, ...el.children]) sizes.observe(each);
    el.addEventListener("scroll", look, { passive: true });
    return () => {
      sizes.disconnect();
      el.removeEventListener("scroll", look);
    };
  }, [area, look]);
  const { scrolls, seen } = now;
  useLayoutEffect(() => {
    if (!scrolls) return;
    const el = area.current;
    // The keys reach it only while it scrolls.
    return () => {
      if (el && document.activeElement === el) el.closest<HTMLElement>("[data-row]")?.focus({ preventScroll: true });
    };
  }, [area, scrolls]);
  /** `look` tells `seen` as it is now: for a press, which may come before the next frame. */
  return { scrolls, seen, look };
}
