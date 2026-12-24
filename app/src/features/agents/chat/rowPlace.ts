// Places inside a drawn row, in CSS px that the scale of the display does not change.
import type { Place } from "./places";

export const rowAt = (box: HTMLElement, position: number) => box.querySelector<HTMLElement>(`[data-row="${position}"]`);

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

const chunksOf = (row: HTMLElement) => [...row.querySelectorAll<HTMLElement>("[data-chunk]")];

/** The piece of the text at a distance from the top of the row. */
export function chunkAt(row: HTMLElement, inside: number): HTMLElement | undefined {
  const chunks = chunksOf(row);
  return chunks.find((each) => topIn(each) + each.offsetHeight > inside) ?? chunks.at(-1);
}

/**
 * How far below the top of the row a kept place is. What was open in it then may be folded now, so it is
 * no further than the row, or the piece of its text, is high. `undefined`: its text is not drawn yet.
 */
export function insideOf(row: HTMLElement, { chunk, offset }: Pick<Place, "chunk" | "offset">): number | undefined {
  if (chunk === undefined) return Math.min(offset, row.offsetHeight);
  const chunks = chunksOf(row);
  // A fold that is closed has no text to wait for.
  if (!chunks.length && !row.querySelector("button[aria-expanded='false']")) return undefined;
  const found = chunks.find((each) => each.dataset.chunk === String(chunk));
  // The text is another one now, or it is folded.
  if (!found) return 0;
  const top = topIn(found);
  // What stands below the text belongs to the last piece.
  return found === chunks.at(-1)
    ? Math.min(top + offset, row.offsetHeight)
    : top + Math.min(offset, found.offsetHeight);
}
