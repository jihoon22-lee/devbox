import { createContext, startTransition } from "react";
import { flushSync } from "react-dom";
import type { Place } from "../places";

/** When reopening the list, draw the saved chunk before the list measures it. */
export const ReadingPlace = createContext<Place | undefined>(undefined);

const waiting = new WeakMap<Element, () => void>();

/** A browser selection may span parts that aren't in the viewport yet. */
export function drawSelection(root: Element, range?: Range) {
  const parts = [...root.querySelectorAll("[data-pending-part]")].filter(
    (part) => !range || range.intersectsNode(part),
  );
  if (parts.length)
    flushSync(() => {
      for (const part of parts) waiting.get(part)?.();
    });
}

/** One queue per mounted answer. Scrolls take priority over filling in the rest, one part per frame. */
export function deferredParts() {
  const pending = new Set<Element>();
  let observer: IntersectionObserver | undefined;
  let frame: number | undefined;

  const next = () => {
    const part = pending.values().next().value;
    if (part) startTransition(() => waiting.get(part)?.());
    // The ref cleanup schedules the next part only once React has committed this one.
  };
  const schedule = () => {
    if (pending.size && frame === undefined) frame = requestAnimationFrame(next);
  };

  return (part: Element, draw: () => void) => {
    pending.add(part);
    waiting.set(part, draw);
    if (typeof IntersectionObserver !== "undefined") {
      observer ??= new IntersectionObserver(
        (entries) => {
          for (const entry of entries) if (entry.isIntersecting) waiting.get(entry.target)?.();
        },
        { rootMargin: "100%" },
      );
      observer.observe(part);
    }
    schedule();
    return () => {
      const first = pending.values().next().value === part;
      pending.delete(part);
      waiting.delete(part);
      observer?.unobserve(part);
      if (first && frame !== undefined) {
        cancelAnimationFrame(frame);
        frame = undefined;
        schedule();
      }
    };
  };
}
