import type { RenderedNote } from "../../rpc/gen/rpc";
import { invalidateBlocks } from "./blockIndex";
import { type dressCallouts, foldCallout } from "./dressCallouts";
import { liftMarks, type ReadBlock } from "./readMarks";
import type { Section } from "./readSections";
import { type QuotePreviews, restingCallouts } from "./restingCallouts";
import { mapRestingSelection, type SectionEntry } from "./restingFocus";
import { restingText } from "./restingText";
import { sanitizePreview } from "./safeHtml";

type Draw = (box: HTMLElement) => void | (() => void);

/** Images report their new height after layout. Remember the last known end
 * of this drawing, including adjustments made before the next scroll event. */
export function trackReadingEnd(host: HTMLElement) {
  const viewport = host.parentElement!;
  let endTop: number | undefined;
  const atEnd = () => {
    const top = viewport.scrollTop;
    const reached = top > 0 && viewport.scrollHeight - viewport.clientHeight - top <= 1;
    if (reached) endTop = top;
    // A resize may precede load without the reader moving.
    else if (endTop !== top) endTop = undefined;
    return reached;
  };
  const restore = () => {
    viewport.scrollTop = viewport.scrollHeight - viewport.clientHeight;
    endTop = viewport.scrollTop || undefined;
  };
  return {
    atEnd,
    restore,
    watch(moved?: () => void) {
      const scroll = () => {
        atEnd();
        moved?.();
      };
      const imageLoaded = (event: Event) => {
        if (!(event.target instanceof HTMLImageElement)) return;
        // A user scroll can precede its event, even within the same frame.
        if (endTop !== undefined && viewport.scrollTop === endTop) restore();
        else endTop = undefined;
        moved?.();
      };
      viewport.addEventListener("scroll", scroll);
      host.addEventListener("load", imageLoaded, true);
      return () => {
        viewport.removeEventListener("scroll", scroll);
        host.removeEventListener("load", imageLoaded, true);
      };
    },
  };
}

/** Only one set of headings is in the document at any time. The light
 * version keeps outline navigation available outside the expanded window. */
export function readWindow(
  host: HTMLElement,
  result: RenderedNote,
  sections: Section[],
  decorate: typeof dressCallouts,
  draw: Draw,
  end = trackReadingEnd(host),
) {
  const viewport = host.parentElement!;
  const marks: ReadBlock[] = [];
  const checkboxes = new Map<string, boolean>();
  const folded = new Map<number, boolean[]>();
  const active = new Set<number>();
  // A shared layout can be open in two readers with different editing rights.
  const taskStops = new Set<HTMLElement>();
  let tasksEnabled = true;
  let live = true;
  const slots = sections.map((part, i) => {
    const box = document.createElement("div");
    box.setAttribute("data-reading-section", String(i));
    const mark: ReadBlock = { at: part.at, element: box };
    marks.push(mark);
    return {
      part,
      box,
      mark,
      blocks: undefined as ReadBlock[] | undefined,
      cancel: undefined as (() => void) | undefined,
    };
  });
  host.dataset.windowed = "";

  function tabStop(box: HTMLElement, enabled: boolean | undefined) {
    if (enabled) box.tabIndex = 0;
    else box.removeAttribute("tabindex");
  }

  function rest(i: number, previews?: QuotePreviews) {
    const { part, box, mark, blocks } = slots[i]!;
    mark.resting = restingCallouts(part, result.html, decorate, blocks, previews);
    // Fresh boxes only need attributes. Avoid asking for a DOMStringMap and a
    // CSSStyleDeclaration for every section before it ever reaches the screen.
    box.setAttribute("data-resting", "");
    if (box.hasAttribute("style")) box.style.height = part.height + "px";
    else box.setAttribute("style", `height: ${part.height}px`);
    if (part.tasks && !part.controls) taskStops.add(box);
    tabStop(box, part.controls || (part.tasks && tasksEnabled));
    box.replaceChildren(...restingText(mark.resting));
  }

  function remember(box: HTMLElement) {
    for (const input of box.querySelectorAll<HTMLInputElement>("input[data-task]"))
      checkboxes.set(input.dataset.task!, input.checked);
  }
  function materialize(i: number, entry?: SectionEntry) {
    const slot = slots[i]!;
    const { part, box } = slot;
    const content = sanitizePreview(result.html.slice(part.start, part.end));
    const rows = liftMarks(content);
    decorate(content);
    for (const input of content.querySelectorAll<HTMLInputElement>("input[data-task]"))
      input.checked = checkboxes.get(input.dataset.task!) ?? input.checked;
    const previous = folded.get(i);
    if (previous) {
      for (const [n, button] of content
        .querySelectorAll<HTMLButtonElement>("[data-callout-title] > button")
        .entries()) {
        const body = button.parentElement?.nextElementSibling;
        if (previous[n] !== undefined && body instanceof HTMLElement) foldCallout(button, body, !previous[n]);
      }
    }
    if (entry) {
      entry.restore = mapRestingSelection(slot.mark, content, rows);
      if (!entry.restore) return false;
      expanded.delete(box);
      box.removeAttribute("data-selection-end");
    }
    taskStops.delete(box);
    slot.mark.resting = undefined;
    box.removeAttribute("data-resting");
    if (box === host.ownerDocument.activeElement) box.tabIndex = -1;
    else box.removeAttribute("tabindex");
    box.style.height = "";
    box.replaceChildren(content);
    slot.blocks = rows;
    active.add(i);
    slot.cancel = draw(box) || undefined;
    return true;
  }
  const expanded = new Set<HTMLElement>();
  let initialized = false;
  const refresh = (first: number, last: number, anchor?: HTMLElement, atEnd = false, entry?: SectionEntry) => {
    if (!initialized) {
      initialized = true;
      // Only the initial pass shares text labels. Never keep a detached DOM or a changed fold.
      const previews: QuotePreviews = new Map();
      // Fill off-screen sections before insertion. Visible ones need a connected box for draw().
      const fragment = document.createDocumentFragment();
      for (let i = 0; i < slots.length; i++) {
        if (i < first || i > last) rest(i, previews);
        fragment.append(slots[i]!.box);
      }
      host.replaceChildren(fragment);
      moved();
    }
    const removed: number[] = [];
    const saved = anchor?.getBoundingClientRect().top;
    // Replacing descendants between the two endpoints preserves the range.
    // Pinning every section it crosses would grow the DOM with each drag.
    const selection = host.ownerDocument.getSelection();
    const endpoints = new Set<HTMLElement>();
    if (selection && !selection.isCollapsed) {
      for (let node of [selection.anchorNode, selection.focusNode]) {
        while (node && node.parentNode !== host) node = node.parentNode;
        if (node instanceof HTMLElement) endpoints.add(node);
      }
    }
    for (const index of active) {
      const { part, box } = slots[index]!;
      if ((index >= first && index <= last) || box.contains(host.ownerDocument.activeElement) || endpoints.has(box))
        continue;
      // Measure old sections together before changing the tree.
      if (box.offsetHeight) part.height = box.offsetHeight;
      removed.push(index);
    }
    // Find can select a wrapped line below the estimated height. Give only
    // its endpoints room, keeping the native range and source offsets intact.
    let resized = false;
    for (const box of expanded) {
      if (endpoints.has(box)) continue;
      expanded.delete(box);
      box.removeAttribute("data-selection-end");
      resized = true;
    }
    for (const box of endpoints) {
      if (expanded.has(box) || !box.hasAttribute("data-resting")) continue;
      expanded.add(box);
      box.dataset.selectionEnd = "";
      resized = true;
    }
    let changed = removed.length > 0;
    for (const index of removed) {
      const slot = slots[index]!;
      remember(slot.box);
      const titles = slot.box.querySelectorAll("[data-callout-title] > button");
      if (titles.length) {
        slot.part.controls = true;
        folded.set(
          index,
          [...titles].map((button) => button.getAttribute("aria-expanded") === "true"),
        );
      }
      slot.cancel?.();
      slot.cancel = undefined;
      rest(index);
      slot.blocks = undefined;
      active.delete(index);
    }
    for (let i = Math.max(0, first); i <= Math.min(slots.length - 1, last); i++) {
      const { box } = slots[i]!;
      const selected = endpoints.has(box);
      if (active.has(i) || (selected && box !== entry?.target)) continue;
      if (materialize(i, selected ? entry : undefined)) changed = true;
    }
    if (!changed && !resized) return false;
    if (changed) {
      marks.length = 0;
      for (const slot of slots) {
        if (slot.blocks?.length) for (const block of slot.blocks) marks.push(block);
        else marks.push(slot.mark);
      }
      invalidateBlocks(marks);
    }
    if (atEnd) end.restore();
    else if (anchor && saved !== undefined) {
      const height = viewport.getBoundingClientRect().height;
      if (height) viewport.scrollTop += ((anchor.getBoundingClientRect().top - saved) * viewport.offsetHeight) / height;
    }
    return true;
  };
  function reveal(index: number) {
    // The first frame checks the actual viewport. Until then, use the window
    // height as an upper bound so preparing an anchor needs no extra layout.
    const zoom = Number(host.ownerDocument.documentElement.style.zoom) || 1;
    const height = Math.ceil((host.ownerDocument.defaultView?.innerHeight ?? 0) / zoom);
    const tall = !initialized && height > 0 && slots[index]!.part.height > 2 * height;
    // A short estimate can clamp a restored anchor to the end of the page.
    // Measure that neighbour now so the next frame will not follow a false End.
    const room = (slots[index + 1]?.part.height ?? 0) > height;
    refresh(index - 1, tall && room ? index : index + 1);
  }
  /** Last source boundary no later than the requested line. */
  const prepare = (at: number) => {
    if (!live) return;
    let low = 0,
      high = slots.length;
    while (low + 1 < high) {
      const mid = (low + high) >>> 1;
      if (slots[mid]!.part.at <= at) low = mid;
      else high = mid;
    }
    // A late resize can ask for the same line again. Keep any other visible sections.
    if (!active.has(low)) reveal(low);
  };
  const atScreen = (y: number) => {
    let lo = 0,
      hi = slots.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (slots[mid]!.box.getBoundingClientRect().bottom <= y) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  };
  let frame = 0;
  const moved = () => {
    if (!live || !initialized || frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const rect = viewport.getBoundingClientRect();
      if (!live || !rect.height) return;
      const first = atScreen(rect.top);
      const last = atScreen(rect.bottom);
      const atEnd = end.atEnd();
      // Expand the next section a screen ahead. Keep it for another screen
      // when moving back, so crossing the boundary repeatedly keeps controls.
      const ahead = active.has(last + 1) ? 2 : 1;
      const near = slots[last]!.box.getBoundingClientRect().bottom <= rect.bottom + ahead * rect.height;
      if (refresh(first - 1, near ? last + 1 : last, slots[first]!.box, atEnd)) moved();
    });
  };
  const focus = (event: FocusEvent) => {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.hasAttribute("data-resting")) return;
    const index = Number(target.dataset.readingSection);
    const backward =
      event.relatedTarget instanceof Node &&
      !!(target.compareDocumentPosition(event.relatedTarget) & Node.DOCUMENT_POSITION_FOLLOWING);
    const entry: SectionEntry = { target };
    refresh(index - 1, index + 1, target, false, entry);
    const controls = [
      ...target.querySelectorAll<HTMLElement>(
        'a[tabindex="0"], button:not(:disabled), input:not(:disabled), details > summary',
      ),
    ].filter((node) => !node.closest("[hidden]"));
    (backward ? controls.at(-1) : controls[0])?.focus();
    entry.restore?.();
  };
  // Native Home/End can keep animating against stale heights while sections are replaced.
  // Jump once in the focused reader. The usual scroll handler measures the destination.
  const jump = (event: KeyboardEvent) => {
    if (
      (event.key !== "Home" && event.key !== "End") ||
      event.defaultPrevented ||
      !event.cancelable ||
      event.isComposing ||
      event.keyCode === 229 ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey ||
      viewport.tabIndex !== 0
    )
      return;
    const target = event.target;
    if (!(target instanceof HTMLElement) || target !== host.ownerDocument.activeElement || target.isContentEditable)
      return;
    if (target !== viewport) {
      if (!host.contains(target) || !target.matches("a[role=link][data-href],a[role=link][data-wiki]")) return;
      for (let node = target.parentElement; node && node !== viewport; node = node.parentElement) {
        if (node.matches("[contenteditable],[role],[data-database-host],button,summary,pre,[data-wide]")) return;
        const style = getComputedStyle(node);
        if ([style.overflowX, style.overflowY].some((value) => value === "auto" || value === "scroll")) return;
      }
    }
    const selection = host.ownerDocument.getSelection();
    if (
      selection &&
      (!selection.isCollapsed || (selection.focusNode instanceof Text && viewport.contains(selection.focusNode)))
    )
      return;
    if (!viewport.clientHeight || viewport.scrollHeight <= viewport.clientHeight) return;
    event.preventDefault();
    if (event.key === "End") end.restore();
    else viewport.scrollTop = 0;
  };
  viewport.addEventListener("keydown", jump);
  const stopEnd = end.watch(moved);
  host.ownerDocument.addEventListener("selectionchange", moved);
  host.addEventListener("focusin", focus);
  const sizes = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(moved);
  sizes?.observe(viewport);
  sizes?.observe(host);
  return {
    marks,
    prepare,
    setTasks(enabled: boolean, update: (box: HTMLElement) => void) {
      if (tasksEnabled !== enabled) {
        tasksEnabled = enabled;
        for (const box of taskStops) tabStop(box, enabled);
      }
      for (const index of active) update(slots[index]!.box);
    },
    // Let the reader restore its anchor before choosing a default window.
    start() {
      if (live && !initialized) reveal(0);
    },
    stop() {
      live = false;
      for (const index of active) slots[index]!.cancel?.();
      if (frame) cancelAnimationFrame(frame);
      sizes?.disconnect();
      viewport.removeEventListener("keydown", jump);
      stopEnd();
      host.ownerDocument.removeEventListener("selectionchange", moved);
      host.removeEventListener("focusin", focus);
      host.removeAttribute("data-windowed");
      invalidateBlocks(marks);
      marks.length = 0;
      slots.length = 0;
      active.clear();
      taskStops.clear();
      expanded.clear();
      host.replaceChildren();
    },
  };
}
