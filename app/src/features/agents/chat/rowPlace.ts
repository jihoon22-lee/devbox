// Places inside a drawn row, in CSS px that the scale of the display does not change.
import type { Place } from "./places";
import { sourceTop } from "./sourcePlace";

export const rowAt = (box: HTMLElement, position: number) => box.querySelector<HTMLElement>(`[data-row="${position}"]`);

/** The box of the buttons that answer a request. */
export const answersIn = (row: HTMLElement) => row.querySelector<HTMLElement>("[data-answers]");

export function positionOf(target: EventTarget | null): number | undefined {
  const row = target instanceof Element ? target.closest<HTMLElement>("[data-row]") : null;
  return row ? Number(row.dataset.row) : undefined;
}

/** How far below the top of what the list measures of its row `el` begins. */
export function topIn(el: HTMLElement) {
  let top = 0;
  for (let at: HTMLElement | null = el; at && !at.dataset.index; at = at.offsetParent as HTMLElement | null)
    top += at.offsetTop;
  return top;
}

export const childrenOf = (el: Element | null | undefined) => [...(el?.children ?? [])] as HTMLElement[];
/** The parts of the text of the row. Each holds some of its pieces. A search through a long text would take long. */
const partsOf = (row: HTMLElement) => childrenOf(row.querySelector("[data-part]")?.parentElement);

/** The one at a distance from the top of the row. They stand one below the other: only a few of them are measured. */
function boxAt(boxes: HTMLElement[], inside: number): HTMLElement | undefined {
  let from = 0;
  let to = boxes.length - 1;
  while (from < to) {
    const middle = (from + to) >> 1;
    const box = boxes[middle]!;
    if (topIn(box) + box.offsetHeight > inside) to = middle;
    else from = middle + 1;
  }
  return boxes[from];
}

/** The piece of the text at a distance from the top of the row. It is asked for at every drawing of the list. */
export const chunkAt = (row: HTMLElement, inside: number): HTMLElement | undefined =>
  boxAt(childrenOf(boxAt(partsOf(row), inside)), inside);

/**
 * A pending part may use a single text node for several chunks. Measure their actual line
 * starts only when saving or restoring a place. The usual scroll path still looks at boxes.
 */
function startsIn(box: HTMLElement): number[] {
  const starts = box.dataset.chunkStarts;
  if (!starts) return [0];
  const walker = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  const top = box.getBoundingClientRect().top;
  const zoom = box.currentCSSZoom || 1;
  let text = walker.nextNode() as Text | null;
  let current = 0;
  return starts.split(",").map((at) => {
    const index = Number(at);
    if (!index) return 0;
    while (text && current + text.length <= index) {
      current += text.length;
      text = walker.nextNode() as Text | null;
    }
    if (!text) return box.offsetHeight;
    range.setStart(text, index - current);
    range.collapse(true);
    return Math.max(0, (range.getBoundingClientRect().top - top) / zoom);
  });
}

export function placeInChunk(box: HTMLElement, offset: number) {
  const starts = startsIn(box);
  const here = Math.max(
    0,
    starts.findLastIndex((top) => top <= offset),
  );
  return { chunk: Number(box.dataset.chunk) + here, offset: offset - starts[here]! };
}

/**
 * How far below the top of the row a kept place is. What was open in it then may be folded now, so it is
 * no further than the row, or the piece of its text, is high. `undefined`: its text is not drawn yet.
 */
export function insideOf(
  row: HTMLElement,
  { chunk, source, offset }: Pick<Place, "chunk" | "source" | "offset">,
): number | undefined {
  if (source !== undefined) {
    const top = sourceTop(row, source);
    if (top !== undefined) return Math.max(0, Math.min(top + offset, row.offsetHeight));
    if (row.querySelector("[data-reading]")) return undefined;
    return 0;
  }
  if (chunk === undefined) return Math.min(offset, row.offsetHeight);
  const parts = partsOf(row);
  // A fold that is closed has no text to wait for.
  if (!parts.length && !row.querySelector("button[aria-expanded='false']")) return undefined;
  const number = (each: Element | null) => Number((each as HTMLElement | null)?.dataset.chunk);
  const part = parts.findLast((each) => number(each.firstElementChild) <= chunk);
  const found = childrenOf(part).findLast((each) => number(each) <= chunk);
  // The text is another one now, or it is folded.
  if (!found) return 0;
  const starts = startsIn(found);
  const index = chunk - number(found);
  const start = starts[index];
  if (start === undefined) return 0;
  const top = topIn(found) + start;
  // What stands below the text belongs to the last piece.
  return found === parts.at(-1)?.lastElementChild
    ? Math.min(top + offset, row.offsetHeight)
    : top + Math.min(offset, (starts[index + 1] ?? found.offsetHeight) - start);
}
