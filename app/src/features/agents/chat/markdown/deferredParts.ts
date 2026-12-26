import { createContext, startTransition } from "react";
import type { Place } from "../places";

/** When reopening the list, draw the saved chunk before the list measures it. */
export const ReadingPlace = createContext<Place | undefined>(undefined);

/** One queue per mounted answer. Scrolls take priority over filling in the rest, one part per frame. */
export function deferredParts() {
  const pending = new Map<Element, () => void>();
  let observer: IntersectionObserver | undefined;
  let frame: number | undefined;

  const next = () => {
    const part = pending.keys().next().value;
    if (part) startTransition(() => pending.get(part)?.());
    // The ref cleanup schedules the next part only once React has committed this one.
  };
  const schedule = () => {
    if (pending.size && frame === undefined) frame = requestAnimationFrame(next);
  };

  return (part: Element, draw: () => void) => {
    pending.set(part, draw);
    if (typeof IntersectionObserver !== "undefined") {
      observer ??= new IntersectionObserver(
        (entries) => {
          for (const entry of entries) if (entry.isIntersecting) pending.get(entry.target)?.();
        },
        { rootMargin: "100%" },
      );
      observer.observe(part);
    }
    schedule();
    return () => {
      const first = pending.keys().next().value === part;
      pending.delete(part);
      observer?.unobserve(part);
      if (first && frame !== undefined) {
        cancelAnimationFrame(frame);
        frame = undefined;
        schedule();
      }
    };
  };
}
