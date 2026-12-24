// Where each conversation was being read, also after the app was closed.

/**
 * The first visible row, the first visible chunk of it if it has chunks, the distance from the top
 * of that to the top of the list, and the last row the conversation had when the reader left its end.
 */
export interface Place {
  position: number;
  chunk?: number;
  offset: number;
  last: number;
  atMs: number;
}

const KEEP = 100;
const keyOf = (popout: boolean) => (popout ? "devbox.chatPlaces.popout" : "devbox.chatPlaces");

const isPlace = (value: unknown): value is Place => {
  const place = value as Place | null;
  return (
    typeof place === "object" &&
    [place?.position, place?.offset, place?.last, place?.atMs, place?.chunk ?? 0].every(Number.isFinite)
  );
};

function read(popout: boolean): Record<string, Place> {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(keyOf(popout)) ?? "{}");
    if (typeof stored !== "object" || !stored || Array.isArray(stored)) return {};
    return Object.fromEntries(Object.entries(stored).filter(([, place]) => isPlace(place)));
  } catch {
    return {};
  }
}

export function readPlace(task: string, popout: boolean): Place | undefined {
  return read(popout)[task];
}

/** `undefined`: the reader is at the end. Every popout is a window of its own, so only the own task is changed. */
export function savePlace(task: string, popout: boolean, place: Place | undefined): void {
  const { [task]: before, ...others } = read(popout);
  if (!before && !place) return;
  const places = Object.entries(place ? { ...others, [task]: place } : others);
  places.sort(([, a], [, b]) => b.atMs - a.atMs);
  try {
    localStorage.setItem(keyOf(popout), JSON.stringify(Object.fromEntries(places.slice(0, KEEP))));
  } catch {
    // Without storage the conversation opens at its end.
  }
}
