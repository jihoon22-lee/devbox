// Places inside a drawn row, in CSS px that the scale of the display does not change.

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

const chunksOf = (row: HTMLElement) =>
  [...row.querySelectorAll<HTMLElement>("[data-chunk]")].filter((chunk) => !chunk.closest("details:not([open])"));

/** The piece of the text at a distance from the top of the row. */
export function chunkAt(row: HTMLElement, inside: number): HTMLElement | undefined {
  const chunks = chunksOf(row);
  return chunks.find((each) => topIn(each) + each.offsetHeight > inside) ?? chunks.at(-1);
}

/** `undefined`: the text of the row is not drawn yet. */
export function insideOf(row: HTMLElement, chunk: number, offset: number): number | undefined {
  const chunks = chunksOf(row);
  if (!chunks.length) return undefined;
  const found = chunks.find((each) => each.dataset.chunk === String(chunk));
  // The text is another one now.
  return found ? topIn(found) + offset : 0;
}
