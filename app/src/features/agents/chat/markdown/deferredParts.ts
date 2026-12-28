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

  // A wrapped preview can be taller than its estimate. Reveal the pressed part,
  // the two ends, and any selected middle parts that have entered the viewport.
  let expanded: Set<Element> | undefined;
  const reveal = () => {
    if (!expanded) return;
    const selection = getSelection();
    const ends = [pressed];
    if (selection && !selection.isCollapsed) ends.push(selection.anchorNode, selection.focusNode);
    const needed = new Set<Element>();
    for (const node of ends) {
      const part = (node instanceof Element ? node : node?.parentElement)?.closest("[data-pending-part]");
      if (part && mounted.has(part)) needed.add(part);
    }
    if (selection?.rangeCount && !selection.isCollapsed) {
      const range = selection.getRangeAt(0);
      for (const [part, change] of held)
        if (
          change !== "headings" &&
          change.visible &&
          part.hasAttribute("data-pending-part") &&
          range.intersectsNode(part)
        )
          needed.add(part);
    }
    for (const part of expanded) {
      if (needed.has(part)) continue;
      expanded.delete(part);
      part.removeAttribute("data-selecting");
    }
    for (const part of needed) {
      if (expanded.has(part)) continue;
      expanded.add(part);
      part.setAttribute("data-selecting", "");
    }
  };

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
  const retry = (next: EventTarget | null = null) => {
    for (const [part, change] of held) {
      // Native Tab can run microtasks between focusout and focusin while the body is focused.
      if (next instanceof Node && part.contains(next)) continue;
      // A whole-row selection can hold thousands of headings. Keep their restoration interruptible.
      if (change === "headings") {
        held.delete(part);
        waiting.add(part);
      } else apply(part, change);
    }
    schedule();
  };
  const selectionChanged = () => {
    reveal();
    // A subsequent Find can arrive just as a previously held viewport change is released.
    if (held.size) flushSync(retry);
  };
  const focusChanged = ({ relatedTarget }: FocusEvent) => {
    // Wait for the new focus or selection before releasing the old preview.
    // A focusout can itself come from a React commit.
    if (!held.size) return;
    queueMicrotask(() => {
      if (!held.size) return;
      reveal();
      flushSync(() => retry(relatedTarget));
    });
  };
  const press = (event: PointerEvent) => {
    pressed = event.target instanceof Node ? event.target : null;
    reveal();
  };
  const release = () => {
    pressed = null;
    selectionChanged();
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
      // Code line groups share this observer logic but have no fixed preview height.
      if (part.hasAttribute("data-part")) expanded = new Set();
      document.addEventListener("selectionchange", selectionChanged);
      document.addEventListener("focusout", focusChanged);
      document.addEventListener("pointerdown", press, true);
      document.addEventListener("pointerup", release, true);
      document.addEventListener("pointercancel", release, true);
      window.addEventListener("blur", release);
    }
    mounted.set(part, draw);
    if (typeof IntersectionObserver !== "undefined") {
      observer ??= new IntersectionObserver(
        (entries) => {
          // A returning answer may have hundreds of distant previews. Skip their first
          // observation without reading zoom, scheduling state or flushing React.
          const changes = entries.filter(
            ({ target, isIntersecting }) =>
              !first.delete(target) || isIntersecting || !target.hasAttribute("data-pending-part"),
          );
          if (!changes.length) return;
          // Find, a press or Tab can reach the displayed node as soon as the callback returns.
          // Commit the batch in the same turn as the selection and focus checks.
          flushSync(() => {
            for (const { target, isIntersecting, boundingClientRect } of changes) {
              // The observer reports the scaled box. CSS height uses the unscaled measurement.
              const height = boundingClientRect.height / (target.currentCSSZoom || 1);
              apply(target, { visible: isIntersecting, height });
            }
            if (held.size || expanded?.size) reveal();
          });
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
      if (expanded?.delete(part)) part.removeAttribute("data-selecting");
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
      document.removeEventListener("selectionchange", selectionChanged);
      document.removeEventListener("focusout", focusChanged);
      document.removeEventListener("pointerdown", press, true);
      document.removeEventListener("pointerup", release, true);
      document.removeEventListener("pointercancel", release, true);
      window.removeEventListener("blur", release);
    };
  };
}
