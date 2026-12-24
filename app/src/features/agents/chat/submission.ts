import { RpcError } from "../../../rpc/client";

/**
 * The requests of a conversation that have no answer yet. Pressing again with the same text must
 * carry the same number, or the daemon would take it for a second instruction, also after the
 * window was closed. Every window shares the store, so each call reads it anew and changes only
 * its own entry.
 */
export interface Submission {
  requestId: string;
  how: "send" | "queue";
}
type Sent = Submission & { task: string; hash: string };
/** An instruction on its way back to the draft. */
type Returning = { task: string; instruction: string; text: string };
interface Book {
  sent: Sent[];
  back: Returning[];
}

const KEY = "devbox.chatSubmits";
/**
 * The unanswered numbers this window asked with. Another window that sees one arrive forgets it
 * in the shared store, while the draft of this window still has to be emptied.
 */
const mine = new Map<string, Sent>();
/** The instructions this window asked to take back: only it puts their text into a draft by itself. */
const asked = new Set<string>();
/** What the storage did not take: this window goes on from it. */
let unsaved: string | null = null;

function read(): Book {
  try {
    const book = JSON.parse(unsaved ?? localStorage.getItem(KEY) ?? "{}") as Partial<Book> | null;
    return {
      sent: Array.isArray(book?.sent) ? book.sent : [],
      back: Array.isArray(book?.back) ? book.back : [],
    };
  } catch {
    return { sent: [], back: [] };
  }
}
function write(book: Book) {
  const raw = JSON.stringify(book);
  try {
    localStorage.setItem(KEY, raw);
    unsaved = null;
  } catch {
    unsaved = raw;
  }
}

/** What a window that is opened anew starts without. For tests, which share one module. */
export const forgetWindow = () => {
  mine.clear();
  asked.clear();
};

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

const heldFor = (book: Book, task: string, hash: string) => {
  const same = (sent: Sent) => sent.task === task && sent.hash === hash;
  return book.sent.find(same) ?? [...mine.values()].find(same);
};
/** Whether a content went out and has no answer yet, from this window or another one. */
export const isOut = (task: string, key: string) => !!heldFor(read(), task, textHash(key));

/**
 * The number and way to send a content with: those of the unanswered request for it, if there is one.
 * `key` is its `contentKey`: a text and a command that read the same are two requests.
 */
export function submission(task: string, key: string, how: Submission["how"]): Submission {
  const book = read();
  const hash = textHash(key);
  const held = heldFor(book, task, hash);
  const next: Sent = held ?? { task, hash, how, requestId: crypto.randomUUID() };
  if (!held) write({ ...book, sent: [...book.sent, next] });
  mine.set(next.requestId, next);
  return { requestId: next.requestId, how: next.how };
}

export const asRpcError = (error: unknown) => (error instanceof RpcError ? error : new RpcError("internal"));

/** Whether a request that failed this way may still have been taken: its number is kept then. */
export const unanswered = (error: RpcError) => error.code === "connection_lost" || error.code === "internal";

/** Whether this window still waits to learn what became of a number it asked with. */
export const pending = (requestId: string) => mine.has(requestId);

/** The daemon answered this number. */
export function settled(requestId: string): void {
  mine.delete(requestId);
  const book = read();
  const sent = book.sent.filter((entry) => entry.requestId !== requestId);
  if (sent.length !== book.sent.length) write({ ...book, sent });
}

/** Of the numbers the daemon was seen to have, those remembered here. They are forgotten. */
export function known(task: string, ids: string[]): { requestId: string; hash: string }[] {
  const book = read();
  const seen = new Set(ids);
  const found = new Map<string, Sent>();
  for (const entry of [...mine.values(), ...book.sent])
    if (entry.task === task && seen.has(entry.requestId)) found.set(entry.requestId, entry);
  const sent = book.sent.filter((entry) => !found.has(entry.requestId));
  if (sent.length !== book.sent.length) write({ ...book, sent });
  for (const requestId of found.keys()) mine.delete(requestId);
  return [...found.values()].map(({ requestId, hash }) => ({ requestId, hash }));
}

/** Kept before the daemon is asked to take an instruction back: afterwards its text is nowhere else. */
export function returning(task: string, instruction: string, text: string): void {
  const book = read();
  const back = book.back.filter((entry) => entry.task !== task || entry.instruction !== instruction);
  write({ ...book, back: [...back, { task, instruction, text }] });
  asked.add(instruction);
}

export const askedHere = (instruction: string) => asked.has(instruction);

/** Takes the text out. */
export function returned(task: string, instruction: string): string | undefined {
  const book = read();
  const found = book.back.find((entry) => entry.task === task && entry.instruction === instruction);
  if (found) write({ ...book, back: book.back.filter((entry) => entry !== found) });
  asked.delete(instruction);
  return found?.text;
}

/** The texts of this task that are still on their way. */
export function returns(task: string): { instruction: string; text: string }[] {
  return read()
    .back.filter((entry) => entry.task === task)
    .map(({ instruction, text }) => ({ instruction, text }));
}
