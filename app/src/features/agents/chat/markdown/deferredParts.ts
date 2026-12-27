import { createContext, startTransition } from "react";
import { flushSync } from "react-dom";
import type { Place } from "../places";

/** When reopening the list, draw the saved chunk before the list measures it. */
export const ReadingPlace = createContext<Place | undefined>(undefined);

type Draw = (visible: boolean, height?: number) => void;
type Change = { visible: boolean; height?: number } | "headings";
const restoring = (part: Element) => part.hasAttribute("data-restoring-headings");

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
  let idle: number | undefined;
  let pressed: Node | null = null;

  const apply = (part: Element, change: Change) => {
    const draw = mounted.get(part);
    if (!draw) return;
    // A viewport change takes precedence even if a selection delays it.
    waiting.delete(part);
    // Keyboard entry can already have opened the group between the frame and this callback.
    if (change === "headings" && !restoring(part)) {
      held.delete(part);
      return;
    }
    const selection = getSelection();
    const selected = selection?.rangeCount && !selection.isCollapsed && selection.getRangeAt(0).intersectsNode(part);
    if (selected || part.contains(pressed) || part.contains(document.activeElement)) {
      held.set(part, change);
      return;
    }
    held.delete(part);
    if (change === "headings") draw(false);
    else draw(change.visible, change.height);
  };
  const retry = (event?: Event) => {
    for (const [part, change] of held) {
      // During focusout activeElement can briefly be the body. Do not
      // remove the next control between Tab and its focus event.
      if (event instanceof FocusEvent && event.relatedTarget instanceof Node && part.contains(event.relatedTarget))
        continue;
      // A whole-row selection can hold thousands of headings. Keep their restoration interruptible.
      if (change === "headings") {
        held.delete(part);
        waiting.add(part);
      } else apply(part, change);
    }
    schedule();
  };
  const press = (event: PointerEvent) => {
    pressed = event.target instanceof Node ? event.target : null;
  };
  const release = () => {
    pressed = null;
    retry();
  };

  // Without viewport observations all parts must eventually be formatted. Otherwise only
  // restore headings in distant groups. Give the viewport and user input the first turn.
  const restore = () => {
    idle = undefined;
    const draw = () => {
      let count = observer ? 4 : 1;
      for (const part of waiting) {
        apply(part, observer ? "headings" : { visible: true });
        if (part.hasAttribute("data-preview-group") || --count === 0) break;
      }
    };
    // Native Find can select a compact text node as soon as this callback returns.
    // Commit a small batch of headings in the same turn as its selection check.
    if (observer) flushSync(draw);
    else startTransition(draw);
    schedule();
  };
  const schedule = () => {
    if (waiting.size && frame === undefined && idle === undefined)
      frame = requestAnimationFrame(() => {
        frame = undefined;
        if (observer && typeof requestIdleCallback === "function")
          idle = requestIdleCallback(restore, { timeout: 120 });
        else restore();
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
    }
    if (!observer || restoring(part)) {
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
      if (idle !== undefined) cancelIdleCallback(idle);
      idle = undefined;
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
