import type { Feed } from "./feed";
import {
  activeAttempts,
  changed,
  SUBMISSIONS_KEY as KEY,
  type SentParts,
  startAttempt,
  stopAttempt,
} from "./submitAttempts";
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
  outcome?: "unknown" | "dismissed" | "refused";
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
type Returning = Recovery & { task: string; stopHash?: string };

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
export type Stop = {
  task: string;
  stamp?: string;
  hash: string;
  key: string;
  pending?: string;
  /** This press has no submission yet. The key authorizes recovery only. */
  copy?: Back & { notSent: true };
};

// Only a superseded interrupt can hand its recovery to a new press. A
// withdrawal or a refusal can have identical words but a different origin.
function otherReturns(book: Book, task: string, hash: string, copy?: Back) {
  return book.back.filter(
    (row) => row.task !== task || !!row.owner || !row.notSent || row.stopHash !== hash || !copy || !sameBody(row, copy),
  );
}

export function watchStop(task: string, stamp: string | undefined, hash: string, copy?: Back): Stop | undefined {
  const book = checkedBook();
  if (!book) return;
  const prior = book.sent.find((s) => s.task === task && s.hash === hash);
  const stop: Stop = { task, stamp, hash, pending: prior?.requestId, key: crypto.randomUUID() };
  // An existing receipt owns its copy until that same number is settled.
  if (!prior && copy) stop.copy = { ...copy, notSent: true };
  const sent = book.sent.map((row) => (row === prior && !row.copy && copy ? { ...row, copy } : row));
  // Replacing an interrupt revokes its authority, never its only recovery copy.
  const saved = prior?.copy ?? copy;
  const back = otherReturns(book, task, hash, saved);
  for (const old of book.stops ?? []) {
    if (old.task !== task || !old.copy || (saved && old.hash === hash && sameBody(old.copy, saved))) continue;
    back.push({ ...old.copy, task, instruction: old.key, stopHash: old.hash });
  }
  const stops = (book.stops ?? []).filter((item) => item.task !== task);
  if (write(book, { sent, back, stops: [...stops, stop] }, true)) return stop;
}

export function holding(book: Book, stop: Stop): boolean {
  return (
    !!book.stops?.some((item) => item.key === stop.key) &&
    (!stop.pending || book.sent.some((item) => item.requestId === stop.pending))
  );
}

export function releaseStop(stop: Stop, book = checkedBook()) {
  if (book?.stops?.some((item) => item.key === stop.key))
    write(book, { ...book, stops: book.stops.filter((item) => item.key !== stop.key) }, true);
}

export function removeSubmissions(book: Book, tasks: ReadonlySet<string>) {
  const keep = (entry: { task: string }) => !tasks.has(entry.task);
  const sent = book.sent.filter(keep);
  const back = book.back.filter(keep);
  const stops = book.stops?.filter(keep);
  if (sent.length !== book.sent.length || back.length !== book.back.length || stops?.length !== book.stops?.length)
    write(book, { sent, back, stops });
}

const KEEP_TASKS = 100;
/** Keep only local changes. Copying the entire book here would bring back
 * a different window's receipts after that window has settled them. */
interface Unsaved {
  book: Book;
  answered: Map<string, Sent>;
  dismissed: Map<string, Sent>;
  removed: Returning[];
  stops: Set<string>;
}
let unsaved: Unsaved | null = null;
const sameReturn = (a: Returning, b: Returning) =>
  a.task === b.task && a.instruction === b.instruction && sameRecovery(a, b);
const sameCall = (a: Sent, b?: Sent) => !!b && JSON.stringify(a) === JSON.stringify(b);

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
/** Only a complete read can authorize an update to the shared store. */
export function checkedBook() {
  const saved = sharedBook();
  return saved && read(saved);
}
export const localBook = (): Book => unsaved?.book ?? { sent: [], back: [] };
export function read(shared = sharedBook()): Book {
  if (!shared) return localBook();
  if (!unsaved) return shared;
  const { book, answered, dismissed, removed, stops } = unsaved;
  // A later call or a new withdrawal of the same instruction belongs to its new owner.
  const sent = shared.sent
    .map((row) => (sameCall(row, dismissed.get(row.requestId)) ? { ...row, copy: undefined } : row))
    .filter((row) => !sameCall(row, answered.get(row.requestId)));
  for (const entry of book.sent) if (!sent.some((s) => s.requestId === entry.requestId)) sent.push(entry);
  const back = shared.back.filter((row) => !removed.some((old) => sameReturn(old, row)));
  for (const row of book.back)
    if (!back.some((s) => s.task === row.task && s.instruction === row.instruction)) back.push(row);
  return { back, sent, stops: shared.stops?.filter((stop) => !stops.has(stop.key)) };
}

function remember(before: Book | undefined, next: Book) {
  const local: Unsaved = unsaved ?? {
    book: { sent: [], back: [] },
    answered: new Map(),
    dismissed: new Map(),
    removed: [],
    stops: new Set(),
  };
  const prior = before ?? local.book;
  const remaining = new Map(next.sent.map((row) => [row.requestId, row]));
  for (const row of prior.sent) {
    const now = remaining.get(row.requestId);
    if (!now) local.answered.set(row.requestId, row);
    else if (row.copy && !now.copy) local.dismissed.set(row.requestId, row);
  }
  const shared = new Set(prior.sent.filter((row) => !local.book.sent.includes(row)).map((row) => row.requestId));
  const sent = next.sent.filter((row) => !shared.has(row.requestId));
  const stored = prior.back.filter((row) => !local.book.back.includes(row));
  for (const row of stored) if (!next.back.some((item) => sameReturn(row, item))) local.removed.push(row);
  const back = next.back.filter((row) => !stored.some((old) => sameReturn(row, old)));
  for (const stop of prior.stops ?? []) if (!next.stops?.some((row) => row.key === stop.key)) local.stops.add(stop.key);
  unsaved = { ...local, book: { sent, back } };
}

function persist(book: Book, verify: boolean) {
  const raw = JSON.stringify(book);
  try {
    localStorage.setItem(KEY, raw);
    return !verify || localStorage.getItem(KEY) === raw;
  } catch {
    return false;
  }
}
/** Return whether the change reached storage, even when it can also be kept locally. */
export function write(before: Book | undefined, book: Book, requireShared = false) {
  // A window may have closed before it could release a waiting interrupt.
  // Once its previous submission is settled, holding() can never accept it.
  if (book.stops?.some((stop) => stop.pending && !stop.copy)) {
    const pending = new Set(book.sent.map((row) => row.requestId));
    const stops = book.stops.filter((stop) => stop.copy || !stop.pending || pending.has(stop.pending));
    if (stops.length !== book.stops.length) book = { ...book, stops };
  }
  const saved = !!before && persist(book, requireShared);
  if (saved) unsaved = null;
  else if (requireShared) return false;
  else remember(before, book);
  changed();
  return saved;
}

/** A final refusal is already durable even when moving the words into the
 * recovery list failed. A cancelled question can still be resumed. */
export function receiptCopy(row?: Pick<Sent, "copy" | "outcome">) {
  return row?.copy && row.outcome === "refused" ? { ...row.copy, notSent: true as const } : row?.copy;
}

/** The draft does not hold the original. Transfer its only copy in a
 * single write. A failed transfer must leave the original receipt intact. */
export function keepUnsent(requestId: string, result: "cancel" | "refused") {
  const book = checkedBook();
  const row = book?.sent.find((entry) => entry.requestId === requestId);
  if (!book || !row?.copy || row.unresolved !== 0) return;
  const prior = book.back.find((entry) => entry.task === row.task && entry.instruction === requestId);
  if (prior && (prior.owner || !sameBody(prior, row.copy))) return;
  const back = book.back.filter((entry) => entry !== prior);
  back.push({ ...row.copy, task: row.task, instruction: requestId, notSent: true });
  const sent = result === "cancel" ? book.sent : book.sent.filter((entry) => entry !== row);
  write(book, { ...book, sent, back }, true);
}

export function takeReturn(
  book: Book,
  task: string,
  instruction: string,
  by?: "submission" | Recovery,
): Back | undefined {
  const found = book.back.find((entry) => entry.task === task && entry.instruction === instruction);
  // A user can put the backup in the draft or dismiss it. Neither action
  // proves delivery. Only a definitive refusal also retires the number.
  const sent = book.sent.find((entry) => entry.task === task && entry.requestId === instruction);
  const stop = book.stops?.find((entry) => entry.task === task && entry.key === instruction);
  const copy = !found?.owner ? (receiptCopy(sent) ?? stop?.copy) : undefined;
  const current = found ?? copy;
  if (by === "submission" ? !!found?.owner : by && (!current || !sameRecovery(current, by))) return;
  if (!current) return;
  const next =
    !copy || !sent
      ? book.sent
      : sent.outcome === "refused" && sent.unresolved === 0
        ? book.sent.filter((entry) => entry !== sent)
        : book.sent.map((entry) => (entry === sent ? { ...entry, copy: undefined } : entry));
  // A peer that took or dismissed these words also revoked the waiting press.
  const stops = book.stops?.filter(
    (item) => item !== stop && (item.task !== task || !!found?.owner || item.pending !== instruction),
  );
  if (!write(book, { stops, sent: next, back: book.back.filter((entry) => entry !== found) })) return;
  return { text: current.text, command: current.command, images: current.images };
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
 * legacy numbers without outcomes or recovery copies use the 100-task cache. */
export function latest(sent: Sent[]): Sent[] {
  const tasks = [...new Set(sent.map(({ task }) => task).reverse())].slice(0, KEEP_TASKS);
  return sent.filter(
    ({ task, parts, stamp, outcome, copy }) =>
      !!copy || !!parts || !!stamp || outcome === "unknown" || tasks.includes(task),
  );
}

/** Reserve the copy and its number in one write. A refusal settles only
 * the call that received it, even when another caller has already closed. */
export function reserveCall(
  book: Book,
  sent: Sent,
  active: { requestId: string }[],
  before?: { stamp?: string; stop?: string },
) {
  const { task, parts, requestId, hash, how } = sent;
  // The short-lived image lease only needs IDs. Keep the original in one place.
  const attempt = parts ? startAttempt({ task, parts, requestId, hash, how }) : undefined;
  if (parts && !attempt) return;
  const previous = book.sent.find((entry) => entry.requestId === requestId);
  const next = book.sent.map(
    (row): Sent =>
      row.task !== task || row.outcome === "refused" || active.some((a) => a.requestId === row.requestId)
        ? row
        : { ...row, outcome: "dismissed" },
  );
  const entry: Sent = {
    ...sent,
    copy: previous?.copy ?? sent.copy,
  };
  countCalls(entry, previous, how, "start");
  if (previous) next[book.sent.indexOf(previous)] = entry;
  else next.push(entry);
  const stops = book.stops?.filter((stop) => {
    if (stop.key === before?.stop) return false;
    if (stop.task !== task || stop.hash !== hash) return true;
    // The same words may have been typed again in a new window. The
    // receipt takes over their recovery in this write, before the RPC.
    if (stop.copy && entry.copy && sameBody(stop.copy, entry.copy)) return false;
    return stop.stamp !== sent.stamp && (!before || stop.stamp !== before.stamp);
  });
  // The number survives a cancelled confirmation. Its negative receipt
  // described the earlier call only, even if the new answer never arrives.
  const back = otherReturns(book, task, hash, entry.copy).map((row) =>
    row.task === task && row.instruction === requestId && row.notSent ? { ...row, notSent: undefined } : row,
  );
  if (!write(book, { ...book, back, sent: latest(next), stops }, true)) {
    if (attempt) stopAttempt(attempt.id);
    return;
  }
  return { task, requestId, attempt, how };
}

export type Result = "cancel" | "lost" | "answered" | "refused";
/** After an answer the caller settles the entire receipt. Only a definitive
 * negative reply decrements the number of independent outstanding calls. */
export function finishCall(own: ReturnType<typeof reserveCall>, result: Result, saved?: Book | null) {
  if (!own) return;
  if (own.attempt) stopAttempt(own.attempt.id);
  const book = saved === undefined ? checkedBook() : saved;
  if (!book) return "pending";
  if (result === "answered") {
    const sent = book.sent.filter((row) => row.requestId !== own.requestId);
    const back = book.back.filter((row) => row.owner || row.task !== own.task || row.instruction !== own.requestId);
    if (sent.length === book.sent.length && back.length === book.back.length) return "settled";
    return write(book, { ...book, sent, back }) ? "settled" : "pending";
  }
  const row = book.sent.find((entry) => entry.requestId === own.requestId);
  if (!row) return "settled";
  countCalls(row, row, own.how, result);
  if (result === "refused" && row.unresolved === 0) row.outcome = "refused";
  if (!write(book, book, true)) {
    if (own.attempt) changed();
    return "pending";
  }
  return row.unresolved === 0 ? "last" : "pending";
}

/** Unknown requests keep their numbers but no longer block a press. */
export function unknownRequests(task: string) {
  const pending = read().sent.filter(
    (row) => row.task === task && row.parts && row.outcome !== "dismissed" && row.outcome !== "refused",
  );
  if (!pending.length) return [];
  const active = activeAttempts();
  return pending.filter((row) => !active.some((a) => a.requestId === row.requestId)).map((row) => row.requestId);
}

export const pendingText = (task: string) =>
  read().sent.some((entry) => entry.task === task && !entry.parts && entry.outcome === "unknown");

/** The tasks a request or a text of is on its way. */
export const submitTasks = (): string[] => {
  const { sent, back, stops = [] } = read();
  return [...sent, ...back, ...stops, ...activeAttempts()].map((entry) => entry.task);
};

export function forgetBook() {
  unsaved = null;
}
