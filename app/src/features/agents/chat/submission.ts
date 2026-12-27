import { RpcError } from "../../../rpc/client";
import type { ChatContent, QueuedInstruction, SubmitInstruction } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import {
  composingDrafts,
  type Draft,
  draftOf,
  endsIn,
  latestDraft,
  putLast,
  sharedDraft,
  stampOf,
  takeSent,
  useDrafts,
  wroteHereSince,
} from "../detail/drafts";
import { writing } from "../detail/writing";
import { instructionOf } from "../quotes/quote";
import { contentKey, contentOf } from "./content";
import type { Feed } from "./feed";
import { partsOf, settleParts, storedParts, unsavedParts, useParts, wasDeleted } from "./parts/parts";
import { dropUploads, uploadTasks } from "./parts/upload";
import {
  type Attempt,
  activeAttempts,
  changed,
  forgetTimers,
  type SentParts,
  startAttempt,
  stopAttempt,
} from "./submitAttempts";
import {
  type Back,
  type Book,
  forgetBook,
  latest,
  read,
  type Sent,
  type Submission,
  sharedBook,
  textHash,
  write,
} from "./submitBook";
import type { SendHow } from "./useSend";

export { subscribeSubmissions } from "./submitAttempts";
export { type Submission, textHash } from "./submitBook";

/**
 * The unanswered numbers this window asked with. Another window that sees one arrive forgets it
 * in the shared store, while the draft of this window still has to be emptied.
 */
const mine = new Map<string, Sent>();
/** The text and the version of the draft each of them first went out from. */
const firstSent = new Map<string, { text: string; version: number }>();
/** The instructions this window asked to take back: only it puts their text into a draft by itself. */
const asked = new Set<string>();
/** Unknown requests keep their numbers but no longer block a press. */
export function unknownRequests(task: string) {
  const pending = read().sent.filter((row) => row.task === task && row.parts && row.outcome !== "dismissed");
  if (!pending.length) return [];
  const active = activeAttempts();
  return pending.filter((row) => !active.some((a) => a.requestId === row.requestId)).map((row) => row.requestId);
}

export const pendingText = (task: string) =>
  read().sent.some((entry) => entry.task === task && !entry.parts && entry.outcome === "unknown");
/** What a window that is opened anew starts without. For tests, which share one module. */
export const forgetWindow = () => {
  forgetTimers();
  dropUploads(uploadTasks());
  forgetBook();
  mine.clear();
  firstSent.clear();
  asked.clear();
};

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

// An unanswered send must keep its number even when the user retyped the
// same words to check whether it arrived. Once confirmed, the entry is gone.
const heldFor = (book: Book, task: string, hash: string, parts?: SentParts, active?: Attempt[]) => {
  const same = (sent: Sent) =>
    sent.task === task && sent.hash === hash && (!parts || (!!sent.parts && sameParts(sent.parts, parts)));
  // Another window can confirm an entry and remove it from the shared book
  // before this window reads the conversation. Its local fallback belongs
  // only to the original revision. A new copy of those words is a new send.
  const known = book.sent.find(same) ?? [...mine.values()].find((s) => same(s) && s.stamp === stampOf(task));
  if (known || !parts) return known;
  const live = active?.find(same);
  return live && { task, hash, parts, requestId: live.requestId, how: live.how };
};
/** The number with which a content went out and has no answer yet, from this window or another one. */
export const outAs = (task: string, key: string) => heldFor(read(), task, textHash(key))?.requestId;

/** An unanswered request keeps its number. Each call using it owns only its own attempt. */
function start(book: Book, sent: Sent, active: Attempt[], requireShared = true) {
  const { task, parts, requestId } = sent;
  const attempt = parts ? startAttempt({ ...sent, parts }) : undefined;
  if (parts && !attempt) return;
  // A new send dismisses the warning. An exact retry may itself lose its answer.
  const next = book.sent.map((row): Sent => {
    if (row.task !== task || active.some((a) => a.requestId === row.requestId)) return row;
    return { ...row, outcome: row.requestId === requestId ? "unknown" : "dismissed" };
  });
  if (!next.some((s) => s.requestId === requestId))
    next.push(requireShared && !parts ? { ...sent, outcome: "unknown" } : sent);
  if (!write({ ...book, sent: latest(next) }, requireShared)) {
    if (attempt) stopAttempt(attempt.id);
    return;
  }
  mine.set(requestId, sent);
  return { attempt };
}
class Blocked extends Error {
  constructor(readonly why: "checking" | "storage" | "changed") {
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
  start(book, sent, activeAttempts(), false);
  return { requestId: sent.requestId, how: sent.how };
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

function consume(task: string, parts?: SentParts, first?: { text: string; version: number }, stamp?: string) {
  const clear = () => !first || takeSent(task, first.text, first.version, stamp);
  return parts ? settleParts(task, parts, clear) : clear();
}

/** Of the numbers the daemon was seen to have, those remembered here. They are forgotten. `first`: sent from here. */
export function known(
  task: string,
  ids: string[],
  waitForDraft?: () => void,
): { requestId: string; hash: string; parts?: SentParts; first?: { text: string; version: number } }[] {
  const book = read();
  const seen = new Set(ids);
  const found = new Map<string, Sent>();
  for (const entry of [...mine.values(), ...book.sent])
    if (entry.task === task && seen.has(entry.requestId)) found.set(entry.requestId, entry);
  // A queue update can beat the storage event with the original draft.
  // Never forget the number in a window that cannot settle that revision.
  if (found.size && (sharedDraft(task) !== "same" || composingDrafts.has(task))) {
    waitForDraft?.();
    return [];
  }
  const ready = [...found.values()].flatMap(({ requestId, hash, parts, stamp }) => {
    const here = draftOf(task);
    const first =
      firstSent.get(requestId) ??
      (stamp && stampOf(task) === stamp ? { text: here.text, version: here.version } : undefined);
    // A pre-version receipt and draft give no proof that this is the
    // original. Keep both until the user checks with that same number.
    const legacy =
      !stamp && !first && !stampOf(task) && here.text && hash === textHash(contentKey(outgoing(task).content));
    if (legacy || !consume(task, parts, first, stamp)) {
      found.delete(requestId);
      return [];
    }
    mine.delete(requestId);
    firstSent.delete(requestId);
    return [{ requestId, hash, first, parts }];
  });
  const sent = book.sent.filter((entry) => !found.has(entry.requestId));
  if (sent.length !== book.sent.length) write({ ...book, sent });
  return ready;
}

/** Kept before the daemon is asked to take an instruction back: afterwards its text is nowhere else. */
export function returning(
  task: string,
  instruction: string,
  text: string,
  command?: string,
  images?: string[],
  owner?: string,
): boolean {
  if (wasDeleted(task) || (owner && !sharedBook())) return false;
  const book = read();
  if (!owner && book.back.some((row) => row.task === task && row.instruction === instruction && row.owner)) return true;
  const back = book.back.filter((entry) => entry.task !== task || entry.instruction !== instruction);
  if (!write({ ...book, back: [...back, { task, instruction, text, command, images, owner }] }, !!owner)) return false;
  asked.add(instruction);
  return true;
}

export const askedHere = (instruction: string) => asked.has(instruction);
export const checkReturn = (instruction: string) => asked.delete(instruction);

/** Takes the text out. */
export function returned(task: string, instruction: string, by?: "submission" | { owner: string }): Back | undefined {
  const book = read();
  const found = book.back.find((entry) => entry.task === task && entry.instruction === instruction);
  if (by === "submission" ? !!found?.owner : by && by.owner !== found?.owner) return;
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
  if (wasDeleted(task)) return;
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
  const current = latestDraft(task);
  if (current.trim()) putLast(task, text, current);
  else drafts.write(task, text, command === undefined ? { origin: "outside" } : { name: command, origin: "typed" });
}

/**
 * Where a text went that the draft does not have any more: to the list of those that may have arrived, or to the end
 * of what the draft holds now.
 */
export type Kept = "listed" | "behind";
/** Why the last press did not send. `requestId`: of a request that may still have arrived. */
export interface Notice {
  why: RpcError | "changed" | "uncertain" | "withdrawn" | "repeated" | "storage" | "checking";
  requestId?: string;
  kept?: Kept;
}
export function unsentText({ why, kept }: Notice): string {
  if (why === "changed") return "다른 창에서 초안이 바뀌었습니다. 최신 초안을 확인한 뒤 다시 보내세요.";
  if (why === "uncertain") return "결과 확인 필요. 대화에서 지시가 전달됐는지 먼저 확인하세요.";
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
  stamp?: string;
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
  return {
    content: withParts(task, content),
    text: draft.text.trim(),
    version: draft.version,
    parts,
    stamp: stampOf(task),
  };
}

function sameSnapshot(task: string, out: Omit<Outgoing, "version">, version: number, afterStop = false) {
  const draft = draftOf(task);
  if (
    (!afterStop || !wroteHereSince(task, version)) &&
    (out.stamp !== stampOf(task) || draft.version !== version || draft.text.trim() !== out.text)
  )
    return false;
  const saved = storedParts(task);
  if (!saved || saved.pending.length) return false;
  const { images, quotes } = saved;
  if (!out.parts) return !images.length && !quotes.length;
  return (
    sameParts(out.parts, { images: images.map((i) => i.id), quotes: quotes.map((q) => q.id) }) &&
    quotes.every((q) => q.edit === out.parts?.edits?.[q.id])
  );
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
  afterStop = false,
): Promise<{ how: SendHow } | { notice: Notice } | undefined> {
  const { content } = out;
  const task = feed.id;
  const hash = textHash(contentKey(content));
  const blocked = (why: "checking" | "storage") => ({ notice: { why, kept: keep(feed, out) } });
  const prepare = () => {
    const shared = sharedDraft(task);
    if (shared === "storage" || !sharedBook() || unsavedParts(task)) return blocked("storage");
    if (shared !== "same" || composingDrafts.has(task) || !sameSnapshot(task, out, version, afterStop))
      return { notice: { why: "changed" as const } };
    const draft = draftOf(task);
    const command = content.type === "command" && draft.late ? content.name : undefined;
    if (draft.version === version && (command || (draft.text && !out.stamp))) {
      // Stamp legacy drafts before recording their number. A late command
      // must also survive a reload before the command list arrives.
      if (command) useDrafts.getState().write(task, draft.text, { name: command, origin: draft.origin });
      else useDrafts.getState().set(task, draft.text);
      version = draftOf(task).version;
      out.stamp = stampOf(task);
      if (sharedDraft(task) !== "same") return blocked("storage");
    }
    const book = read();
    const active = activeAttempts();
    if (out.parts && checking(task, { ...out, version }, active)) {
      changed();
      return blocked("checking");
    }
    const prior = heldFor(book, task, hash, out.parts, active);
    const sent: Sent = prior ?? { task, hash, how, stamp: out.stamp, parts: out.parts, requestId: crypto.randomUUID() };
    const running = start(book, sent, active);
    if (!running) return blocked("storage");
    if (!prior) firstSent.set(sent.requestId, { text: out.text, version });
    return { sent, running, prior, first: firstSent.get(sent.requestId) };
  };
  const prepared = await writing(prepare);
  if (!prepared) return { notice: { why: "storage" } };
  if (prepared.notice) return { notice: prepared.notice };
  const { sent, prior, first } = prepared;
  let running: ReturnType<typeof start> = prepared.running;
  const { requestId, parts: sentParts } = sent;
  const anew = !!prior && first?.version !== version;
  const finish = (result: Result) => {
    finishAttempt(running?.attempt, result);
    running = undefined;
  };
  // A question is an answer to the RPC. Its dialog may be left open indefinitely.
  const during = async (rpc: () => Promise<QueuedInstruction>) => {
    if (!running) {
      running = await writing(() => {
        if (unsavedParts(task) || !sharedBook()) throw new Blocked("storage");
        if (composingDrafts.has(task)) throw new Blocked("changed");
        const current = read();
        const live = activeAttempts();
        const retry = heldFor(current, task, hash, out.parts, live);
        if (
          sharedDraft(task) !== "same" ||
          !sameSnapshot(task, out, version) ||
          checking(task, { ...out, version }, live) ||
          (retry && retry.requestId !== requestId)
        )
          throw new Blocked("checking");
        return start(current, sent, live);
      });
      if (!running) throw new Blocked("storage");
    }
    try {
      return await rpc();
    } catch (error) {
      if (
        error instanceof RpcError &&
        (error.code === "agents.folder_trust" ||
          error.code === "agents.work_running" ||
          error.code === "agents.seats_full")
      )
        await writing(() => finish("cancel"));
      throw error;
    }
  };
  const answered = () => {
    if (!sentParts) settled(requestId);
    firstSent.delete(requestId);
    returned(task, requestId, "submission");
  };
  const way: SubmitInstruction["how"] =
    typeof sent.how === "string" ? { type: sent.how } : { type: "steer", turn: sent.how.steer };
  try {
    const row = await call({ requestId, content, how: way }, during);
    if (!row) {
      await writing(() => {
        finish("cancel");
        if (sentParts) firstSent.delete(requestId);
        else if (prior?.outcome !== "unknown") {
          const book = read();
          const held = book.sent.find((row) => row.requestId === requestId);
          if (held) {
            held.outcome = "dismissed";
            write(book);
          }
        }
        keep(feed, out, prior?.requestId);
      });
      return undefined;
    }
    const result = await writing(() => {
      // Two windows can receive the same answer in either order. Once the
      // original has been consumed, do not restore it as a failed retry.
      const consumed = sent.stamp === out.stamp && (stampOf(task) !== out.stamp || sharedDraft(task) === "changed");
      const why =
        row.state === "withdrawn"
          ? "withdrawn"
          : anew && !consumed && row.state === "accepted"
            ? "repeated"
            : undefined;
      // A deliberate retry can be from a later edit. Clear that press only
      // when the daemon took it and it wasn't an already accepted instruction.
      const original = !sentParts || (sent.stamp && sent.stamp === out.stamp) ? { text: out.text, version } : first;
      if (
        why !== "withdrawn" &&
        !consume(task, sentParts, why ? undefined : original, sentParts ? sent.stamp : out.stamp)
      ) {
        finish("lost");
        return { notice: { why: "uncertain", requestId } } as const;
      }
      finish("answered");
      answered();
      if (why) return { notice: { why, kept: keep(feed, out) } } as const;
      return { how: sent.how };
    });
    return result ?? { notice: { why: "uncertain", requestId } };
  } catch (failed) {
    const result = await writing(() => {
      if (failed instanceof Blocked) {
        firstSent.delete(requestId);
        if (failed.why === "changed") return { notice: { why: "changed" } } as const;
        return blocked(failed.why);
      }
      const why = asRpcError(failed);
      const lost = unanswered(why);
      finish(lost ? "lost" : "refused");
      if (!lost) answered();
      return { notice: { why, requestId, kept: keep(feed, out, lost ? requestId : undefined) } };
    });
    return result ?? { notice: { why: "uncertain", requestId } };
  }
}
