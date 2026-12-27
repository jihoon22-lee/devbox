import { changed, SUBMISSIONS_KEY as KEY, type SentParts } from "./submitAttempts";
import type { SendHow } from "./useSend";

/**
 * The requests of a conversation that have no answer yet. Pressing again with the same text must
 * carry the same number, or the daemon would take it for a second instruction, also after the
 * window was closed. Every window shares the store, so each call reads it anew and changes only
 * its own entry.
 */
export interface Submission {
  requestId: string;
  how: SendHow;
}
export type Sent = Submission & {
  task: string;
  hash: string;
  stamp?: string;
  parts?: SentParts;
  outcome?: "unknown" | "dismissed";
};
/** A text on its way back to the draft, with the name of the command it was. */
export interface Back {
  images?: string[];
  text: string;
  command?: string;
}
// A withdrawal and the original submission can be awaiting replies at the
// same time. Only the owner of a refused withdrawal may undo its backup.
type Returning = Back & { task: string; instruction: string; owner?: string };
export interface Book {
  sent: Sent[];
  back: Returning[];
  stops?: Stop[];
}

/** Only the press that is waiting for a turn to stop may use this marker.
 * Any other send of the captured revision consumes it before the RPC. */
export type Stop = { task: string; stamp?: string; hash: string; key: string; pending?: string };

export function watchStop(task: string, stamp: string | undefined, hash: string): Stop | undefined {
  if (!sharedBook()) return;
  const book = read();
  const pending = book.sent.find((s) => s.task === task && s.hash === hash)?.requestId;
  const stop = { task, stamp, hash, pending, key: crypto.randomUUID() };
  // An abandoned marker has no authority in a new window. At most one per task.
  const stops = (book.stops ?? []).filter((item) => item.task !== task);
  if (write({ ...book, stops: [...stops, stop] }, true)) return stop;
}

export function holding(book: Book, stop: Stop): boolean {
  return (
    !!book.stops?.some((item) => item.key === stop.key) &&
    (!stop.pending || book.sent.some((item) => item.requestId === stop.pending))
  );
}

export function releaseStop(stop: Stop) {
  const book = read();
  if (book.stops?.some((item) => item.key === stop.key))
    write({ ...book, stops: book.stops.filter((item) => item.key !== stop.key) }, true);
}

export function removeSubmissions(book: Book, tasks: ReadonlySet<string>) {
  const keep = (entry: { task: string }) => !tasks.has(entry.task);
  const sent = book.sent.filter(keep);
  const back = book.back.filter(keep);
  const stops = book.stops?.filter(keep);
  if (sent.length !== book.sent.length || back.length !== book.back.length || stops?.length !== book.stops?.length)
    write({ sent, back, stops });
}

const KEEP_TASKS = 100;
/** What the storage did not take: this window goes on from it. */
let unsaved: { book: Book; answered: Set<string> } | null = null;

export function sharedBook(): Book | undefined {
  try {
    const book = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Book> | null;
    return {
      sent: Array.isArray(book?.sent) ? book.sent : [],
      back: Array.isArray(book?.back) ? book.back : [],
      stops: Array.isArray(book?.stops) ? book.stops : undefined,
    };
  } catch {
    return undefined;
  }
}
export function read(): Book {
  const shared = sharedBook();
  if (!unsaved) return shared ?? { sent: [], back: [] };
  const { book, answered } = unsaved;
  if (!shared) return book;
  // Every request is recorded before sending. Even a window with local changes
  // must see new reservations in other windows, without restoring a number it has settled.
  const sent = shared.sent.filter((entry) => !answered.has(entry.requestId));
  for (const entry of book.sent) if (!sent.some((s) => s.requestId === entry.requestId)) sent.push(entry);
  const back = shared.back.slice();
  for (const row of book.back)
    if (!back.some((s) => s.task === row.task && s.instruction === row.instruction)) back.push(row);
  return { back, sent, stops: shared.stops };
}
export function write(book: Book, requireShared = false) {
  const raw = JSON.stringify(book);
  try {
    localStorage.setItem(KEY, raw);
    if (requireShared && localStorage.getItem(KEY) !== raw) return false;
    unsaved = null;
  } catch {
    if (requireShared) return false;
    const kept = new Set(book.sent.map((entry) => entry.requestId));
    const answered = unsaved?.answered ?? new Set<string>();
    for (const entry of sharedBook()?.sent ?? []) {
      if (!kept.has(entry.requestId)) answered.add(entry.requestId);
    }
    unsaved = { book, answered };
  }
  changed();
  return true;
}

/** Tells texts apart without keeping them: two FNV-1a runs and the length. */
export function textHash(text: string): string {
  let a = 0x811c9dc5;
  let b = 0x01000193;
  for (let i = 0; i < text.length; i++) {
    a = Math.imul(a ^ text.charCodeAt(i), 0x01000193);
    b = Math.imul(b ^ text.charCodeAt(text.length - 1 - i), 0x01000193);
  }
  return `${text.length}.${(a >>> 0).toString(36)}.${(b >>> 0).toString(36)}`;
}

/** Keep real submissions until the queue or history resolves them. Only
 * legacy numbers without recorded outcomes use the 100-task cache. */
export function latest(sent: Sent[]): Sent[] {
  const tasks = [...new Set(sent.map(({ task }) => task).reverse())].slice(0, KEEP_TASKS);
  return sent.filter(
    ({ task, parts, stamp, outcome }) => !!parts || !!stamp || outcome === "unknown" || tasks.includes(task),
  );
}

export function forgetBook() {
  unsaved = null;
}
