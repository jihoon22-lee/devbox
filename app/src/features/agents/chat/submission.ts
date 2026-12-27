import { RpcError } from "../../../rpc/client";
import type { ChatContent, QueuedInstruction, SubmitInstruction } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { type Draft, draftOf, endsIn, putLast, takeSent, useDrafts } from "../detail/drafts";
import { instructionOf } from "../quotes/quote";
import { contentKey, contentOf } from "./content";
import type { Feed } from "./feed";
import { partsOf, useParts } from "./parts/parts";
import { dropUploads, uploadTasks } from "./parts/upload";
import {
  type Attempt,
  activeAttempts,
  changed,
  forgetTimers,
  SUBMISSIONS_KEY as KEY,
  type SentParts,
  startAttempt,
  stopAttempt,
} from "./submitAttempts";
import type { SendHow } from "./useSend";

export { subscribeSubmissions } from "./submitAttempts";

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
type Sent = Submission & { task: string; hash: string; parts?: SentParts; outcome?: "unknown" | "dismissed" };
/** A text on its way back to the draft, with the name of the command it was. */
interface Back {
  images?: string[];
  text: string;
  command?: string;
}
type Returning = Back & { task: string; instruction: string };
interface Book {
  sent: Sent[];
  back: Returning[];
}

const KEEP_TASKS = 100;
/**
 * The unanswered numbers this window asked with. Another window that sees one arrive forgets it
 * in the shared store, while the draft of this window still has to be emptied.
 */
const mine = new Map<string, Sent>();
/** The text and the version of the draft each of them first went out from. */
const firstSent = new Map<string, { text: string; version: number }>();
/** The instructions this window asked to take back: only it puts their text into a draft by itself. */
const asked = new Set<string>();
/** What the storage did not take: this window goes on from it. */
let unsaved: { book: Book; answered: Set<string> } | null = null;

function sharedBook(): Book | undefined {
  try {
    const book = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Book> | null;
    return {
      sent: Array.isArray(book?.sent) ? book.sent : [],
      back: Array.isArray(book?.back) ? book.back : [],
    };
  } catch {
    return undefined;
  }
}
function read(): Book {
  const shared = sharedBook();
  if (!unsaved) return shared ?? { sent: [], back: [] };
  const { book, answered } = unsaved;
  if (!shared) return book;
  // A request with parts is always recorded before sending. Even a window with local changes
  // must see new reservations in other windows, without restoring a number it has settled.
  const sent = book.sent.filter((entry) => !entry.parts);
  for (const entry of shared.sent) if (entry.parts && !answered.has(entry.requestId)) sent.push(entry);
  return { ...book, sent };
}
/** Unknown requests keep their numbers but no longer block a press. */
export function unknownRequests(task: string) {
  const pending = read().sent.filter((row) => row.task === task && row.parts && row.outcome !== "dismissed");
  if (!pending.length) return [];
  const active = activeAttempts();
  return pending.filter((row) => !active.some((a) => a.requestId === row.requestId)).map((row) => row.requestId);
}
function write(book: Book, requireShared = false) {
  const raw = JSON.stringify(book);
  try {
    localStorage.setItem(KEY, raw);
    unsaved = null;
  } catch {
    if (requireShared) return false;
    const kept = new Set(book.sent.map((entry) => entry.requestId));
    const answered = unsaved?.answered ?? new Set<string>();
    for (const entry of sharedBook()?.sent ?? []) {
      if (entry.parts && !kept.has(entry.requestId)) answered.add(entry.requestId);
    }
    unsaved = { book, answered };
  }
  changed();
  return true;
}

/** What a window that is opened anew starts without. For tests, which share one module. */
export const forgetWindow = () => {
  forgetTimers();
  dropUploads(uploadTasks());
  unsaved = null;
  mine.clear();
  firstSent.clear();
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

/** Keep unanswered attachments until the queue or history resolves them. */
function latest(sent: Sent[]): Sent[] {
  const tasks = [...new Set(sent.map(({ task }) => task).reverse())].slice(0, KEEP_TASKS);
  return sent.filter(({ task, parts }) => !!parts || tasks.includes(task));
}

function sameParts(a: SentParts, b: SentParts) {
  return JSON.stringify([a.images, a.quotes]) === JSON.stringify([b.images, b.quotes]);
}

/** A second window may have sent this selection before we saw a queue row. */
export function checking(task: string, draft?: Outgoing, attempts = activeAttempts()) {
  const { images, quotes } = partsOf(task);
  if (!draft && !images.length && !quotes.length) return false;
  const parts = draft ? draft.parts : { images: images.map((i) => i.id), quotes: quotes.map((q) => q.id) };
  if (!parts) return false;
  let hash: string | undefined;
  for (const entry of attempts) {
    if (entry.task !== task) continue;
    const prior = entry.parts;
    if (!prior.images.some((id) => parts.images.includes(id)) && !prior.quotes.some((id) => parts.quotes.includes(id)))
      continue;
    hash ??= textHash(contentKey((draft ?? outgoing(task)).content));
    if (entry.hash !== hash || !sameParts(prior, parts)) return true;
  }
  return false;
}

const heldFor = (book: Book, task: string, hash: string, parts?: SentParts, active?: Attempt[]) => {
  const same = (sent: Sent) =>
    sent.task === task && sent.hash === hash && (!parts || (!!sent.parts && sameParts(sent.parts, parts)));
  const known = book.sent.find(same) ?? [...mine.values()].find(same);
  if (known || !parts) return known;
  const live = active?.find(same);
  return live && { task, hash, parts, requestId: live.requestId, how: live.how };
};
/** The number with which a content went out and has no answer yet, from this window or another one. */
export const outAs = (task: string, key: string) => heldFor(read(), task, textHash(key))?.requestId;

/** An unanswered request keeps its number. Each call using it owns only its own attempt. */
function start(book: Book, sent: Sent, active: Attempt[]) {
  const { task, parts, requestId } = sent;
  const attempt = parts ? startAttempt({ ...sent, parts }) : undefined;
  if (parts && !attempt) return;
  // A new send dismisses the warning. An exact retry may itself lose its answer.
  const next = book.sent.map((row): Sent => {
    if (row.task !== task || !row.parts || active.some((a) => a.requestId === row.requestId)) return row;
    return { ...row, outcome: row.requestId === requestId ? "unknown" : "dismissed" };
  });
  if (!next.some((s) => s.requestId === requestId)) next.push(sent);
  if (!write({ ...book, sent: latest(next) }, !!parts)) {
    if (attempt) stopAttempt(attempt.id);
    return;
  }
  mine.set(requestId, sent);
  return { attempt };
}
class Blocked extends Error {
  constructor(readonly why: "checking" | "storage") {
    super(why);
  }
}
type Result = "cancel" | "lost" | "answered" | "refused";
function finishAttempt(own: Attempt | undefined, result: Result) {
  if (!own) return;
  stopAttempt(own.id);
  const book = read();
  const other = activeAttempts().some((a) => a.requestId === own.requestId);
  const sent = book.sent.filter((row) => {
    if (row.requestId !== own.requestId) return true;
    if (result === "lost") {
      row.outcome = "unknown";
      return true;
    }
    if (result === "answered") return false;
    return other || (result === "cancel" && !!row.outcome);
  });
  if (result !== "lost") mine.delete(own.requestId);
  write({ ...book, sent });
}

export function submission(task: string, key: string, how: SendHow): Submission {
  const book = read();
  const hash = textHash(key);
  const sent = heldFor(book, task, hash) ?? { task, hash, how, requestId: crypto.randomUUID() };
  start(book, sent, activeAttempts());
  return { requestId: sent.requestId, how: sent.how };
}

export const asRpcError = (error: unknown) => (error instanceof RpcError ? error : new RpcError("internal"));

/** Whether a request that failed this way may still have been taken: its number is kept then. */
export const unanswered = (error: RpcError) =>
  error.code === "connection_lost" || error.code === "result_unknown" || error.code === "internal";

/** The daemon answered this number. */
export function settled(requestId: string): void {
  mine.delete(requestId);
  firstSent.delete(requestId);
  const book = read();
  const sent = book.sent.filter((entry) => entry.requestId !== requestId);
  if (sent.length !== book.sent.length) write({ ...book, sent });
}

/** Of a task in which nothing is sent again. */
export function forgetNumbers(task: string): void {
  for (const [requestId, sent] of mine) if (sent.task === task) settled(requestId);
  const book = read();
  const sent = book.sent.filter((entry) => entry.task !== task);
  if (sent.length !== book.sent.length) write({ ...book, sent });
}

/** Of the numbers the daemon was seen to have, those remembered here. They are forgotten. `first`: sent from here. */
export function known(
  task: string,
  ids: string[],
): { requestId: string; hash: string; parts?: SentParts; first?: { text: string; version: number } }[] {
  const book = read();
  const seen = new Set(ids);
  const found = new Map<string, Sent>();
  for (const entry of [...mine.values(), ...book.sent])
    if (entry.task === task && seen.has(entry.requestId)) found.set(entry.requestId, entry);
  const sent = book.sent.filter((entry) => !found.has(entry.requestId));
  if (sent.length !== book.sent.length) write({ ...book, sent });
  return [...found.values()].map(({ requestId, hash, parts }) => {
    const first = firstSent.get(requestId);
    mine.delete(requestId);
    firstSent.delete(requestId);
    return { requestId, hash, first, parts };
  });
}

/** Kept before the daemon is asked to take an instruction back: afterwards its text is nowhere else. */
export function returning(task: string, instruction: string, text: string, command?: string, images?: string[]): void {
  const book = read();
  const back = book.back.filter((entry) => entry.task !== task || entry.instruction !== instruction);
  write({ ...book, back: [...back, { task, instruction, text, command, images }] });
  asked.add(instruction);
}

export const askedHere = (instruction: string) => asked.has(instruction);

/** Takes the text out. */
export function returned(task: string, instruction: string): Back | undefined {
  const book = read();
  const found = book.back.find((entry) => entry.task === task && entry.instruction === instruction);
  if (found) write({ ...book, back: book.back.filter((entry) => entry !== found) });
  asked.delete(instruction);
  return found && { text: found.text, command: found.command, images: found.images };
}

/** The texts of this task that are still on their way. */
export function returns(task: string): (Back & { instruction: string })[] {
  return read()
    .back.filter((entry) => entry.task === task)
    .map(({ instruction, text, command, images }) => ({ instruction, text, command, images }));
}

/** The tasks a request or a text of is on its way. */
export const submitTasks = (): string[] => {
  const { sent, back } = read();
  return [...sent, ...back, ...activeAttempts()].map((entry) => entry.task);
};
/** Takes away the requests and the texts of these tasks. Their records were deleted. */
export function dropSubmits(tasks: ReadonlySet<string>): void {
  const book = read();
  for (const { task, requestId } of [...mine.values()]) {
    if (!tasks.has(task)) continue;
    mine.delete(requestId);
    firstSent.delete(requestId);
  }
  for (const { task, instruction } of book.back) if (tasks.has(task)) asked.delete(instruction);
  const others = (entry: { task: string }) => !tasks.has(entry.task);
  for (const row of activeAttempts(true)) if (tasks.has(row.task)) stopAttempt(row.id);
  const left = { sent: book.sent.filter(others), back: book.back.filter(others) };
  if (left.sent.length + left.back.length < book.sent.length + book.back.length) write(left);
}

/**
 * The one way a text comes back into the draft: from the queue, or because it did not go. Only an empty draft can take
 * it as a command.
 */
export function intoDraft(task: string, text: string, command?: string, images?: string[]): void {
  // A queue row holds only IDs. The composer reads the metadata before sending is allowed.
  if (images?.length)
    useParts.getState().change(task, (now) => ({
      ...now,
      images: [
        ...now.images,
        ...images
          .filter((id) => !now.images.some((i) => i.id === id))
          .map((id) => ({ id, name: "그림", size: 0, mime: "" })),
      ],
    }));
  const drafts = useDrafts.getState();
  if (drafts.text[task]?.trim()) putLast(task, text);
  else drafts.write(task, text, command === undefined ? { origin: "outside" } : { name: command, origin: "typed" });
}

/**
 * Where a text went that the draft does not have any more: to the list of those that may have arrived, or to the end
 * of what the draft holds now.
 */
export type Kept = "listed" | "behind";
/** Why the last press did not send. `requestId`: of a request that may still have arrived. */
export interface Notice {
  why: RpcError | "withdrawn" | "repeated" | "storage" | "checking";
  requestId?: string;
  kept?: Kept;
}
export function unsentText({ why, kept }: Notice): string {
  if (kept === "listed") return "앞의 지시를 보냈는지 확인하지 못했습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";
  if (why === "checking") return withKept("앞의 지시를 보냈는지 확인하는 중이라 보내지 않았습니다.", kept);
  if (why === "storage") return withKept("보낼 지시를 저장하지 못했습니다. 저장 공간을 확인한 뒤 다시 보내세요.", kept);
  if (why === "withdrawn") return withKept("앞서 되돌린 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다.", kept);
  if (why === "repeated") return withKept("이미 보낸 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다.", kept);
  return withKept(messageText(why.code, why.detail, why.diagnosticId), kept);
}
/** Says as well that the draft has more in it than was written there. */
export const withKept = (said: string, kept?: Kept) =>
  kept === "behind" ? `${said} 앞의 글은 지금 쓰던 글 끝에 넣었습니다.` : said;

const plain = ({ text }: Draft) => contentOf({ text });
function withParts(task: string, content: ChatContent): ChatContent {
  if (content.type === "command") return content;
  const { images, quotes } = partsOf(task);
  return {
    ...content,
    text: instructionOf(content.text, quotes),
    ...(images.length && { images: images.map((i) => i.id) }),
  };
}
/**
 * Whether the draft went out as a text that has no answer yet, and only a list that came later marked it. The next
 * press repeats that text then: it may have arrived, and as a command it would be a second instruction.
 */
export const isOutAsText = (task: string, draft = draftOf(task)) =>
  !!draft.late && !!outAs(task, contentKey(withParts(task, plain(draft))));

export interface Outgoing {
  parts?: SentParts;
  content: ChatContent;
  /** The draft it was taken from. */
  text: string;
  version: number;
}
/** The draft as it goes out now. */
export function outgoing(task: string): Outgoing {
  const draft = draftOf(task);
  const content = isOutAsText(task, draft) ? plain(draft) : contentOf(draft);
  const { images, quotes } = partsOf(task);
  const parts: SentParts | undefined =
    images.length || quotes.length ? { images: images.map((i) => i.id), quotes: quotes.map((q) => q.id) } : undefined;
  if (parts && quotes.length) parts.edits = Object.fromEntries(quotes.map((q) => [q.id, q.edit]));
  return { content: withParts(task, content), text: draft.text.trim(), version: draft.version, parts };
}

const startsWith = (draft: string, text: string) => draft.startsWith(text) && /^(\s|$)/.test(draft.slice(text.length));

/**
 * Keeps a text that was not seen to go, unless the draft, which could be changed meanwhile, still begins or ends with
 * it. Without a `requestId` it certainly did not go, and is added to the draft. With the one it may have arrived with,
 * the queue's list has it, and says so once the conversation was read again. Answers where it went, if that has to
 * be said.
 */
export function keep(
  feed: Pick<Feed, "id" | "missed">,
  { content, text }: Omit<Outgoing, "version">,
  requestId?: string,
): Kept | undefined {
  if (requestId !== undefined) feed.missed(requestId);
  const now = draftOf(feed.id).text.trim();
  if (startsWith(now, text) || endsIn(now, text)) return undefined;
  const command = content.type === "command" ? content.name : undefined;
  if (requestId === undefined) {
    intoDraft(feed.id, text, command, content.type === "text" ? content.images : undefined);
    return now ? "behind" : undefined;
  }
  returning(feed.id, requestId, text, command, content.type === "text" ? content.images : undefined);
  return "listed";
}

/**
 * Sends what was taken from the draft of the task, and takes it out of the draft unless that was changed since. What
 * the app put behind it meanwhile stays. Answers how it went out, or why it did not: the text is kept then.
 * `undefined`: the user cancelled.
 */
export async function post(
  feed: Pick<Feed, "id" | "missed">,
  { version, ...out }: Outgoing,
  how: SendHow,
  call: (
    request: Pick<SubmitInstruction, "requestId" | "content" | "how">,
    during: (rpc: () => Promise<QueuedInstruction>) => Promise<QueuedInstruction>,
  ) => Promise<QueuedInstruction | undefined>,
): Promise<{ how: SendHow } | { notice: Notice } | undefined> {
  const { content } = out;
  const task = feed.id;
  const draft = draftOf(task);
  if (content.type === "command" && draft.late && draft.version === version) {
    // From here on the mark is the draft's own: a window that is opened anew repeats the command too.
    useDrafts.getState().write(task, draft.text, { name: content.name, origin: draft.origin });
    version = draftOf(task).version;
  }
  const book = read();
  const active = activeAttempts();
  const blocked = (why: "checking" | "storage") => ({ notice: { why, kept: keep(feed, out) } });
  if (out.parts && checking(task, { ...out, version }, active)) {
    changed();
    return blocked("checking");
  }
  const hash = textHash(contentKey(content));
  const prior = heldFor(book, task, hash, out.parts, active);
  const sent: Sent = prior ?? { task, hash, how, parts: out.parts, requestId: crypto.randomUUID() };
  let running = start(book, sent, active);
  if (!running) return blocked("storage");
  const { requestId, parts: sentParts } = sent;
  if (!prior) firstSent.set(requestId, { text: out.text, version });
  const first = firstSent.get(requestId);
  const anew = !!prior && first?.version !== version;
  const finish = (result: Result) => {
    finishAttempt(running?.attempt, result);
    running = undefined;
  };
  // A question is an answer to the RPC. Its dialog may be left open indefinitely.
  const during = async (rpc: () => Promise<QueuedInstruction>) => {
    if (!running) {
      const current = read();
      const live = activeAttempts();
      const retry = heldFor(current, task, hash, out.parts, live);
      if (checking(task, { ...out, version }, live) || (retry && retry.requestId !== requestId))
        throw new Blocked("checking");
      running = start(current, sent, live);
      if (!running) throw new Blocked("storage");
    }
    try {
      return await rpc();
    } catch (error) {
      if (
        sentParts &&
        error instanceof RpcError &&
        (error.code === "agents.folder_trust" ||
          error.code === "agents.work_running" ||
          error.code === "agents.seats_full")
      )
        finish("cancel");
      throw error;
    }
  };
  const answered = () => {
    if (!sentParts) settled(requestId);
    firstSent.delete(requestId);
    returned(task, requestId);
  };
  const way: SubmitInstruction["how"] =
    typeof sent.how === "string" ? { type: sent.how } : { type: "steer", turn: sent.how.steer };
  try {
    const row = await call({ requestId, content, how: way }, during);
    if (!row) {
      finish("cancel");
      if (sentParts) firstSent.delete(requestId);
      keep(feed, out, prior?.requestId);
      return undefined;
    }
    finish("answered");
    answered();
    const why = row.state === "withdrawn" ? "withdrawn" : anew && row.state === "accepted" ? "repeated" : undefined;
    if (sentParts && why !== "withdrawn") useParts.getState().sent(task, sentParts);
    if (why) return { notice: { why, kept: keep(feed, out) } };
    if (!sentParts) takeSent(task, out.text, version);
    else if (first) takeSent(task, first.text, first.version);
    return { how: sent.how };
  } catch (failed) {
    if (failed instanceof Blocked) {
      firstSent.delete(requestId);
      return blocked(failed.why);
    }
    const why = asRpcError(failed);
    const lost = unanswered(why);
    finish(lost ? "lost" : "refused");
    if (!lost) answered();
    return { notice: { why, requestId, kept: keep(feed, out, lost ? requestId : undefined) } };
  }
}
