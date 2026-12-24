/** `scrollTop`, `scrollHeight` and `clientHeight` of the list. */
export interface Scroll {
  top: number;
  height: number;
  view: number;
}

/** The reader is at the end within this. */
const END = 24;

const range = (at: Scroll) => at.height - at.view;

/** Under a scaled display the end is a fraction, so it is always compared with some room. */
export const atEnd = (at: Scroll) => range(at) - at.top <= END;

/** Whether the end is still followed after one scroll event. */
export function follows(now: boolean, before: Scroll, after: Scroll): boolean {
  const moved = after.top - before.top;
  // With another height the browser moved the list, not the reader.
  if (moved <= -1 && Math.abs(range(after) - range(before)) < 1) return false;
  return now || (moved > 0 && atEnd(after));
}

/** `scrollTop` while the end is followed. `card`: the oldest open one, which is not passed. */
export function endTop(at: Scroll, card?: { top: number; bottom: number }): number {
  const end = Math.max(0, range(at));
  return card ? Math.max(at.top, Math.min(end, card.bottom - at.view, card.top)) : end;
}
