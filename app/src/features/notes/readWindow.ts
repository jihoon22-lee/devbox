import type { RenderedNote } from "../../rpc/gen/rpc";
import { invalidateBlocks } from "./blockIndex";
import { foldCallout } from "./dressCallouts";
import { liftMarks, type ReadBlock } from "./readMarks";
import type { Section } from "./readSections";
import { restingText } from "./restingText";
import { sanitizePreview } from "./safeHtml";

type Draw = (box: HTMLElement, current: () => boolean) => void | (() => void);

/** Only one set of headings is in the document at any time. The light
 * version keeps outline navigation available outside the expanded window. */
export function readWindow(
  host: HTMLElement,
  result: RenderedNote,
  sections: Section[],
  decorate: (content: DocumentFragment) => void,
  draw: Draw,
) {
  const viewport = host.parentElement!;
  const marks: ReadBlock[] = [];
  const checkboxes = new Map<string, boolean>();
  const folded = new Map<number, boolean[]>();
  const active = new Set<number>();
  const fragment = document.createDocumentFragment();
  let live = true;
  const slots = sections.map((part, i) => {
    const box = document.createElement("div");
    box.dataset.readingSection = String(i);
    const outline = restingText(part, sections[i + 1]);
    const rest = () => {
      box.dataset.resting = "";
      box.style.height = part.height + "px";
      if (part.controls) box.tabIndex = 0;
      else box.removeAttribute("tabindex");
      box.replaceChildren(...outline);
    };
    rest();
    fragment.append(box);
    return {
      part,
      box,
      rest,
      blocks: undefined as ReadBlock[] | undefined,
      cancel: undefined as (() => void) | undefined,
    };
  });
  host.dataset.windowed = "";
  host.replaceChildren(fragment);

  function remember(box: HTMLElement) {
    for (const input of box.querySelectorAll<HTMLInputElement>("input[data-task]"))
      checkboxes.set(input.dataset.task!, input.checked);
  }
  function materialize(i: number) {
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
    box.removeAttribute("data-resting");
    if (box === host.ownerDocument.activeElement) box.tabIndex = -1;
    else box.removeAttribute("tabindex");
    box.style.height = "";
    box.replaceChildren(content);
    slot.blocks = rows;
    active.add(i);
    slot.cancel = draw(box, () => live && slot.blocks === rows) || undefined;
  }
  function selected(box: HTMLElement) {
    const selection = host.ownerDocument.getSelection();
    return !!(selection?.rangeCount && !selection.isCollapsed && selection.getRangeAt(0).intersectsNode(box));
  }
  function keep(box: HTMLElement) {
    return box.contains(host.ownerDocument.activeElement) || selected(box);
  }
  const refresh = (first: number, last: number, anchor?: HTMLElement, atEnd = false) => {
    const removed: number[] = [];
    const saved = anchor?.getBoundingClientRect().top;
    for (const index of active) {
      const { part, box } = slots[index]!;
      if ((index >= first && index <= last) || keep(box)) continue;
      // Measure old sections together before changing the tree.
      if (box.offsetHeight) part.height = box.offsetHeight;
      removed.push(index);
    }
    let changed = removed.length > 0;
    for (const index of removed) {
      const slot = slots[index]!;
      remember(slot.box);
      const titles = slot.box.querySelectorAll("[data-callout-title] > button");
      if (titles.length)
        folded.set(
          index,
          [...titles].map((button) => button.getAttribute("aria-expanded") === "true"),
        );
      slot.cancel?.();
      slot.cancel = undefined;
      slot.blocks = undefined;
      slot.rest();
      active.delete(index);
    }
    for (let i = Math.max(0, first); i <= Math.min(slots.length - 1, last); i++) {
      if (active.has(i) || selected(slots[i]!.box)) continue;
      materialize(i);
      changed = true;
    }
    if (!changed) return false;
    marks.length = 0;
    for (const slot of slots) {
      if (slot.blocks?.length) for (const block of slot.blocks) marks.push(block);
      else marks.push({ at: slot.part.at, element: slot.box });
    }
    invalidateBlocks(marks);
    if (atEnd) viewport.scrollTop = viewport.scrollHeight - viewport.clientHeight;
    else if (anchor && saved !== undefined) {
      const height = viewport.getBoundingClientRect().height;
      if (height) viewport.scrollTop += ((anchor.getBoundingClientRect().top - saved) * viewport.offsetHeight) / height;
    }
    return true;
  };
  /** Last source boundary no later than the requested line. */
  const prepare = (at: number) => {
    let low = 0,
      high = slots.length;
    while (low + 1 < high) {
      const mid = (low + high) >>> 1;
      if (slots[mid]!.part.at <= at) low = mid;
      else high = mid;
    }
    // A late resize can ask for the same line again. Keep any other visible sections.
    if (!active.has(low)) refresh(low - 1, low + 1);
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
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const rect = viewport.getBoundingClientRect();
      if (!live || !rect.height) return;
      const first = atScreen(rect.top);
      const end = viewport.scrollHeight - viewport.clientHeight;
      const atEnd = viewport.scrollTop > 0 && end - viewport.scrollTop <= 1;
      // Shorter sections can expose more of the page without a scroll event.
      if (refresh(first - 1, atScreen(rect.bottom) + 1, slots[first]!.box, atEnd)) moved();
    });
  };
  const focus = (event: FocusEvent) => {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.hasAttribute("data-resting")) return;
    const index = Number(target.dataset.readingSection);
    const backward =
      event.relatedTarget instanceof Node &&
      !!(target.compareDocumentPosition(event.relatedTarget) & Node.DOCUMENT_POSITION_FOLLOWING);
    refresh(index - 1, index + 1, target);
    const controls = [
      ...target.querySelectorAll<HTMLElement>(
        'a[tabindex="0"], button:not(:disabled), input:not(:disabled), details > summary',
      ),
    ].filter((node) => !node.closest("[hidden]"));
    (backward ? controls.at(-1) : controls[0])?.focus();
  };
  refresh(0, 1);
  viewport.addEventListener("scroll", moved);
  host.ownerDocument.addEventListener("selectionchange", moved);
  host.addEventListener("focusin", focus);
  const sizes = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(moved);
  sizes?.observe(viewport);
  sizes?.observe(host);
  moved();
  return {
    marks,
    prepare,
    stop() {
      live = false;
      for (const index of active) slots[index]!.cancel?.();
      if (frame) cancelAnimationFrame(frame);
      sizes?.disconnect();
      viewport.removeEventListener("scroll", moved);
      host.ownerDocument.removeEventListener("selectionchange", moved);
      host.removeEventListener("focusin", focus);
      host.removeAttribute("data-windowed");
    },
  };
}
