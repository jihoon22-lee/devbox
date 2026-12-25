import { RpcError } from "../../../rpc/client";
import type { ChatContent, QueuedInstruction, SubmitInstruction } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { type Draft, draftOf, endsIn, putLast, takeSent, useDrafts } from "../detail/drafts";
import { instructionOf } from "../quotes/quote";
import { contentKey, contentOf } from "./content";
import type { Feed } from "./feed";
import { partsOf, useParts } from "./parts/parts";
import { dropUploads, uploadTasks } from "./parts/upload";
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
interface SentParts {
  images: string[];
  quotes: string[];
}
type Sent = Submission & { task: string; hash: string; parts?: SentParts };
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

const KEY = "devbox.chatSubmits";
/** The numbers of so many tasks are kept. A text in `back` is not dropped for that: it is nowhere else. */
const KEEP_TASKS = 100;
const listeners = new Set<() => void>();
function changed() {
  for (const run of listeners) run();
}
window.addEventListener("storage", (event) => {
  if (event.key === KEY || event.key === null) changed();
});
export function subscribeSubmissions(run: () => void) {
  listeners.add(run);
  return () => listeners.delete(run);
}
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
export function checking(task: string, draft?: Outgoing, book = read()) {
  const { images, quotes } = partsOf(task);
  if (!draft && !images.length && !quotes.length) return false;
  const parts = draft ? draft.parts : { images: images.map((i) => i.id), quotes: quotes.map((q) => q.id) };
  if (!parts) return false;
  let hash: string | undefined;
  for (const entry of [...book.sent, ...mine.values()]) {
    if (entry.task !== task || !entry.parts) continue;
    const prior = entry.parts;
    if (!prior.images.some((id) => parts.images.includes(id)) && !prior.quotes.some((id) => parts.quotes.includes(id)))
      continue;
    hash ??= textHash(contentKey((draft ?? outgoing(task)).content));
    if (entry.hash !== hash || !sameParts(prior, parts)) return true;
  }
  return false;
}

const heldFor = (book: Book, task: string, hash: string, parts?: SentParts) => {
  const same = (sent: Sent) =>
    sent.task === task && sent.hash === hash && (!parts || (!!sent.parts && sameParts(sent.parts, parts)));
  return book.sent.find(same) ?? [...mine.values()].find(same);
};
/** The number with which a content went out and has no answer yet, from this window or another one. */
export const outAs = (task: string, key: string) => heldFor(read(), task, textHash(key))?.requestId;

/**
 * The number and way to send a content with: those of the unanswered request for it, if there is one.
 * `key` is its `contentKey`: a text and a command that read the same are two requests.
 */
export function submission(task: string, key: string, how: SendHow): Submission;
export function submission(
  task: string,
  key: string,
  how: SendHow,
  parts: SentParts | undefined,
  book: Book,
): Submission | undefined;
export function submission(
  task: string,
  key: string,
  how: SendHow,
  parts?: SentParts,
  book = read(),
): Submission | undefined {
  const hash = textHash(key);
  const held = heldFor(book, task, hash, parts);
  const next: Sent = held ?? { task, hash, how, parts, requestId: crypto.randomUUID() };
  if (!held && !write({ ...book, sent: latest([...book.sent, next]) }, !!parts)) return;
  mine.set(next.requestId, next);
  return { requestId: next.requestId, how: next.how };
}

export const asRpcError = (error: unknown) => (error instanceof RpcError ? error : new RpcError("internal"));

/** Whether a request that failed this way may still have been taken: its number is kept then. */
export const unanswered = (error: RpcError) => error.code === "connection_lost" || error.code === "internal";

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
  return [...sent, ...back].map((entry) => entry.task);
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
  why: RpcError | "withdrawn" | "repeated" | "storage";
  requestId?: string;
  kept?: Kept;
}
export function unsentText({ why, kept }: Notice): string {
  if (kept === "listed") return "앞의 지시를 보냈는지 확인하지 못했습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";
  if (why === "storage") return "보낼 지시를 저장하지 못했습니다. 저장 공간을 확인한 뒤 다시 보내세요.";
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
  const parts =
    images.length || quotes.length ? { images: images.map((i) => i.id), quotes: quotes.map((q) => q.id) } : undefined;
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
  call: (request: Pick<SubmitInstruction, "requestId" | "content" | "how">) => Promise<QueuedInstruction | undefined>,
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
  if (out.parts && checking(task, { ...out, version }, book)) {
    changed();
    return;
  }
  const key = contentKey(content);
  const before = heldFor(book, task, textHash(key), out.parts)?.requestId;
  const sent = submission(task, key, how, out.parts, book);
  if (!sent) return { notice: { why: "storage" } };
  const { requestId } = sent;
  const sentParts = mine.get(requestId)?.parts;
  if (before === undefined) firstSent.set(requestId, { text: out.text, version });
  // The same words written again, or found by another window, may be meant as a second instruction.
  const first = firstSent.get(requestId);
  const anew = before !== undefined && first?.version !== version;
  /** The daemon said what became of the number, also of an earlier request whose answer was lost. */
  const answered = () => {
    settled(requestId);
    returned(task, requestId);
  };
  const way: SubmitInstruction["how"] =
    typeof sent.how === "string" ? { type: sent.how } : { type: "steer", turn: sent.how.steer };
  try {
    const row = await call({ requestId, content, how: way });
    // A cancelled first attempt has no outstanding claim on its parts.
    if (!row) {
      if (!before && sentParts) settled(requestId);
      keep(feed, out, before);
      return undefined;
    }
    answered();
    const why = row.state === "withdrawn" ? "withdrawn" : anew && row.state === "accepted" ? "repeated" : undefined;
    if (sentParts && why !== "withdrawn") useParts.getState().sent(task, sentParts);
    if (why) return { notice: { why, kept: keep(feed, out) } };
    if (!sentParts) takeSent(task, out.text, version);
    else if (first) takeSent(task, first.text, first.version);
    return { how: sent.how };
  } catch (failed) {
    const why = asRpcError(failed);
    const lost = unanswered(why);
    if (!lost) answered();
    return { notice: { why, requestId, kept: keep(feed, out, lost ? requestId : undefined) } };
  }
}
