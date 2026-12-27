import { createContext, startTransition } from "react";
import type { Place } from "../places";

/** When reopening the list, draw the saved chunk before the list measures it. */
export const ReadingPlace = createContext<Place | undefined>(undefined);

/** One queue per mounted answer. Scrolls take priority over filling in the rest, one part per frame. */
export function deferredParts() {
  const pending = new Map<Element, () => void>();
  let observer: IntersectionObserver | undefined;
  let frame: number | undefined;

  // Replacing a selection endpoint would collapse the browser selection.
  const selected = (part: Element) => {
    const selection = getSelection();
    return (
      selection && !selection.isCollapsed && (part.contains(selection.anchorNode) || part.contains(selection.focusNode))
    );
  };
  const next = () => {
    for (const [part, draw] of pending) {
      if (selected(part)) continue;
      // Ref cleanup schedules the next part once this one has committed.
      startTransition(draw);
      return;
    }
    document.addEventListener("selectionchange", next, { once: true });
  };
  const schedule = () => {
    if (pending.size && frame === undefined) frame = requestAnimationFrame(next);
  };

  return (part: Element, draw: () => void) => {
    pending.set(part, draw);
    if (typeof IntersectionObserver !== "undefined") {
      observer ??= new IntersectionObserver(
        (entries) => {
          for (const entry of entries)
            if (entry.isIntersecting && !selected(entry.target)) pending.get(entry.target)?.();
        },
        { rootMargin: "100%" },
      );
      observer.observe(part);
    }
    schedule();
    return () => {
      pending.delete(part);
      observer?.unobserve(part);
      document.removeEventListener("selectionchange", next);
      if (frame !== undefined) {
        cancelAnimationFrame(frame);
        frame = undefined;
        schedule();
      }
    };
  };
}
