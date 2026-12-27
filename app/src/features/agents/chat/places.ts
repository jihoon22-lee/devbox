// Where each conversation was being read, also after the app was closed.
import { omit } from "../detail/storage";

/**
 * The first visible row, the first visible chunk of it if it has chunks, the distance from the top
 * of that to the top of the list, and the last row the conversation had when the reader left its end.
 */
export interface Place {
  position: number;
  chunk?: number;
  /** UTF-16 position when the line was read before Markdown chunks existed. */
  source?: number;
  offset: number;
  last: number;
  atMs: number;
}

const KEEP = 100;
/** The tasks whose records were deleted: the list that closes then has no place to save. */
const deleted = new Set<string>();
const keyOf = (popout: boolean) => (popout ? "devbox.chatPlaces.popout" : "devbox.chatPlaces");

const isPlace = (value: unknown): value is Place => {
  const place = value as Place | null;
  return (
    typeof place === "object" &&
    [place?.position, place?.offset, place?.last, place?.atMs].every(Number.isFinite) &&
    (place?.chunk === undefined || (Number.isSafeInteger(place.chunk) && place.chunk >= 0)) &&
    (place?.source === undefined || (Number.isSafeInteger(place.source) && place.source >= 0))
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

function write(popout: boolean, places: Record<string, Place>): void {
  try {
    localStorage.setItem(keyOf(popout), JSON.stringify(places));
  } catch {
    // Without storage the conversation opens at its end.
  }
}

/** `undefined`: the reader is at the end. Every popout is a window of its own, so only the own task is changed. */
export function savePlace(task: string, popout: boolean, place: Place | undefined): void {
  if (deleted.has(task)) return;
  const { [task]: before, ...others } = read(popout);
  if (!before && !place) return;
  const places = Object.entries(place ? { ...others, [task]: place } : others);
  places.sort(([, a], [, b]) => b.atMs - a.atMs);
  write(popout, Object.fromEntries(places.slice(0, KEEP)));
}

/** The tasks a place is kept of. */
export const placeTasks = (): string[] => [read(false), read(true)].flatMap((places) => Object.keys(places));

/** Takes away the places of these tasks for good. Their records were deleted. */
export function dropPlaces(tasks: ReadonlySet<string>): void {
  for (const id of tasks) deleted.add(id);
  for (const popout of [false, true]) {
    const places = read(popout);
    if (Object.keys(places).some((id) => tasks.has(id))) write(popout, omit(places, tasks));
  }
}
