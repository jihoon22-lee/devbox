import type { Feed } from "./feed";
import { changed, SUBMISSIONS_KEY as KEY, type SentParts, startAttempt, stopAttempt } from "./submitAttempts";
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
type Calls = { how: SendHow; unresolved: number; inFlight: number };
export type Sent = Submission & {
  task: string;
  hash: string;
  stamp?: string;
  parts?: SentParts;
  /** Original words while the editor can already contain a different draft. */
  copy?: Back;
  /** Calls that might have reached the daemon. A lost reply or a dead window still counts. */
  unresolved?: number;
  /** Calls whose outcome has not been saved yet. Their confirmation may have been cancelled. */
  inFlight?: number;
  /** Present only when an old turn is still pending alongside a newer press. */
  ways?: Calls[];
  outcome?: "unknown" | "dismissed";
};

export const sameWay = (a: SendHow, b: SendHow) =>
  a === b || (typeof a === "object" && typeof b === "object" && a.steer === b.steer);

/** One receipt can outlive a turn. A negative reply retires only its own
 * mode, even if an older call answers first or another window disappeared.
 * Continue to store one pair of counters for ordinary concurrent presses. */
function countCalls(
  row: Sent,
  previous: Sent | undefined,
  how: SendHow,
  result: "start" | "lost" | "refused" | "cancel",
) {
  const ways: Calls[] =
    previous?.ways?.map((way) => ({ ...way })) ??
    (previous && previous.unresolved !== 0
      ? [{ how: previous.how, unresolved: previous.unresolved ?? 1, inFlight: previous.inFlight ?? 0 }]
      : []);
  let current = ways.find((way) => sameWay(way.how, how));
  if (result === "start") {
    if (!current) {
      current = { how, unresolved: 0, inFlight: 0 };
      ways.push(current);
    }
    current.inFlight++;
    current.unresolved++;
  } else if (current?.inFlight) {
    current.inFlight--;
    if (result !== "lost") current.unresolved--;
  }
  const pending = ways.filter((way) => way.unresolved > 0);
  row.how = pending.at(-1)?.how ?? how;
  row.unresolved = pending.reduce((n, way) => n + way.unresolved, 0);
  const active = pending.reduce((n, way) => n + way.inFlight, 0);
  if (active) row.inFlight = active;
  else delete row.inFlight;
  if (pending.length > 1) row.ways = pending;
  else delete row.ways;
  row.outcome = row.unresolved ? "unknown" : "dismissed";
}

/** A hard close may leave a steer whose button is gone forever. A new
 * press can use its number only after that turn, never in place of a
 * recorded lost reply. The daemon rejects a different way under a taken ID. */
export function afterSteer(held: Sent | undefined, how: SendHow, feed: Partial<Pick<Feed, "conversation">>) {
  if (!held?.inFlight || held.unresolved !== held.inFlight || typeof held.how !== "object") return false;
  const chat = feed.conversation?.();
  return (
    chat?.id === held.task &&
    chat.turn?.id !== held.how.steer &&
    (typeof how === "string" || how.steer === chat.turn?.id)
  );
}

/** A confirmation pauses its own call. If it exposes an older intervention,
 * authorize only the same exception this press already passed. */
export function confirmsMode(
  sent: Sent,
  retry: Sent | undefined,
  before: Sent | undefined,
  feed: Partial<Pick<Feed, "conversation">>,
) {
  if (!retry) return true;
  if (retry.requestId !== sent.requestId) return false;
  if (sameWay(retry.how, sent.how)) return true;
  return (
    !!before &&
    before.requestId === retry.requestId &&
    sameWay(before.how, retry.how) &&
    before.inFlight === retry.inFlight &&
    before.unresolved === retry.unresolved &&
    afterSteer(retry, sent.how, feed)
  );
}

/** A text on its way back to the draft, with the name of the command it was. */
export interface Back {
  images?: string[];
  text: string;
  command?: string;
}
// A withdrawal and the original submission can be awaiting replies at the
// same time. Only the owner of a refused withdrawal may undo its backup.
export type Recovery = Back & { instruction: string; owner?: string; notSent?: true };
type Returning = Recovery & { task: string };

/** An edited reservation may have the same instruction number as a lost
 * submission. A second withdrawal has a new owner even if the words match. */
export const sameBody = (a: Back, b: Back) =>
  a.text === b.text && a.command === b.command && JSON.stringify(a.images ?? []) === JSON.stringify(b.images ?? []);
export const sameRecovery = (a: Back & { owner?: string; notSent?: true }, b: Recovery) =>
  a.owner === b.owner && a.notSent === b.notSent && sameBody(a, b);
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
export function read(shared = sharedBook()): Book {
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

/** Reserve the copy and its number in one write. A refusal settles only
 * the call that received it, even when another caller has already closed. */
export function reserveCall(book: Book, sent: Sent, active: { requestId: string }[], before?: { stamp?: string }) {
  const { task, parts, requestId, hash, how } = sent;
  // The short-lived image lease only needs IDs. Keep the original in one place.
  const attempt = parts ? startAttempt({ task, parts, requestId, hash, how }) : undefined;
  if (parts && !attempt) return;
  const previous = book.sent.find((entry) => entry.requestId === requestId);
  const next = book.sent.map(
    (row): Sent =>
      row.task !== task || active.some((a) => a.requestId === row.requestId) ? row : { ...row, outcome: "dismissed" },
  );
  const entry: Sent = {
    ...sent,
    copy: previous?.copy ?? sent.copy,
  };
  countCalls(entry, previous, how, "start");
  if (previous) next[book.sent.indexOf(previous)] = entry;
  else next.push(entry);
  const stops = book.stops?.filter(
    (s) => s.task !== task || s.hash !== hash || (s.stamp !== sent.stamp && (!before || s.stamp !== before.stamp)),
  );
  // The number survives a cancelled confirmation. Its negative receipt
  // described the earlier call only, even if the new answer never arrives.
  const back = book.back.map((row) =>
    row.task === task && row.instruction === requestId && row.notSent ? { ...row, notSent: undefined } : row,
  );
  if (!write({ ...book, back, sent: latest(next), stops }, true)) {
    if (attempt) stopAttempt(attempt.id);
    return;
  }
  return { requestId, attempt, how };
}

export type Result = "cancel" | "lost" | "answered" | "refused";
/** After an answer the caller settles the entire receipt. Only a definitive
 * negative reply decrements the number of independent outstanding calls. */
export function finishCall(own: ReturnType<typeof reserveCall>, result: Result) {
  if (!own) return;
  if (own.attempt) stopAttempt(own.attempt.id);
  const shared = sharedBook();
  if (!shared) return "pending";
  const book = read(shared);
  const row = book.sent.find((entry) => entry.requestId === own.requestId);
  if (!row) return "settled";
  if (result === "answered") return "last";
  countCalls(row, row, own.how, result);
  if (!write(book, true)) {
    if (own.attempt) changed();
    return "pending";
  }
  return row.unresolved === 0 ? "last" : "pending";
}

export function forgetBook() {
  unsaved = null;
}
