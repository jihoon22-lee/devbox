import { createContext, startTransition } from "react";
import type { Place } from "../places";

/** When reopening the list, draw the saved chunk before the list measures it. */
export const ReadingPlace = createContext<Place | undefined>(undefined);

type Draw = (visible: boolean, height?: number) => void;
interface Change {
  visible: boolean;
  height?: number;
}

/**
 * One observer per answer. A part keeps its text off screen, but only draws its formatting close to
 * the viewport. Changing any selected part can change the text copied between the endpoints.
 */
export function deferredParts() {
  const mounted = new Map<Element, Draw>();
  const first = new WeakSet<Element>();
  const held = new Map<Element, Change>();
  const waiting = new Set<Element>();
  let observer: IntersectionObserver | undefined;
  let frame: number | undefined;
  let pressed: Node | null = null;

  const apply = (part: Element, change: Change) => {
    const draw = mounted.get(part);
    if (!draw) return;
    const selection = getSelection();
    const selected = selection?.rangeCount && !selection.isCollapsed && selection.getRangeAt(0).intersectsNode(part);
    if (selected || part.contains(pressed) || part.contains(document.activeElement)) {
      held.set(part, change);
      return;
    }
    held.delete(part);
    draw(change.visible, change.height);
  };
  const retry = () => {
    for (const [part, change] of held) apply(part, change);
  };
  const press = (event: PointerEvent) => {
    pressed = event.target instanceof Node ? event.target : null;
  };
  const release = () => {
    pressed = null;
    retry();
  };

  // Without viewport observations all parts must eventually be formatted.
  const schedule = () => {
    if (waiting.size && frame === undefined)
      frame = requestAnimationFrame(() => {
        frame = undefined;
        const part = waiting.values().next().value;
        if (!part) return;
        waiting.delete(part);
        startTransition(() => apply(part, { visible: true }));
        schedule();
      });
  };

  return (part: Element, draw: Draw) => {
    if (!mounted.size) {
      document.addEventListener("selectionchange", retry);
      document.addEventListener("focusout", retry);
      document.addEventListener("pointerdown", press, true);
      document.addEventListener("pointerup", release, true);
      document.addEventListener("pointercancel", release, true);
      window.addEventListener("blur", release);
    }
    mounted.set(part, draw);
    if (typeof IntersectionObserver !== "undefined") {
      observer ??= new IntersectionObserver(
        (entries) => {
          for (const { target, isIntersecting, boundingClientRect } of entries) {
            // A returning answer may have hundreds of parts already showing their preview.
            // No need to read the zoom or schedule state updates for those still far away.
            if (first.delete(target) && !isIntersecting && target.hasAttribute("data-pending-part")) continue;
            // The observer reports the scaled box. CSS height uses the unscaled measurement.
            const height = boundingClientRect.height / (target.currentCSSZoom || 1);
            apply(target, { visible: isIntersecting, height });
          }
        },
        { root: part.closest('[role="log"]'), rootMargin: "100% 0px" },
      );
      first.add(part);
      observer.observe(part);
    } else {
      waiting.add(part);
      schedule();
    }
    return () => {
      mounted.delete(part);
      held.delete(part);
      waiting.delete(part);
      observer?.unobserve(part);
      if (mounted.size) return;
      observer?.disconnect();
      observer = undefined;
      if (frame !== undefined) cancelAnimationFrame(frame);
      frame = undefined;
      pressed = null;
      document.removeEventListener("selectionchange", retry);
      document.removeEventListener("focusout", retry);
      document.removeEventListener("pointerdown", press, true);
      document.removeEventListener("pointerup", release, true);
      document.removeEventListener("pointercancel", release, true);
      window.removeEventListener("blur", release);
    };
  };
}
