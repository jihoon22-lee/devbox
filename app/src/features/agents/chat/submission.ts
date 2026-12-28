import type { ChatContent, QueuedInstruction, SubmitInstruction } from "../../../rpc/gen/rpc";
import { acknowledgeInput } from "../detail/draftInput";
import { asksAgain, asRpcError, Blocked, type Kept, type Notice, unanswered } from "./sendNotice";

export { asRpcError, type Kept, type Notice, unanswered, unsentText, withKept } from "./sendNotice";

import {
  checkedDraft,
  composingDrafts,
  type Draft,
  draftOf,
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
import { covered, intoDraft, savedCopy } from "./intoDraft";

export { covered, intoDraft };

import { partsOf, persistedImages, settleParts, storedParts, unsavedParts, wasDeleted } from "./parts/parts";
import { dropUploads, uploadTasks } from "./parts/upload";
import { type Attempt, activeAttempts, changed, forgetTimers, type SentParts, stopAttempt } from "./submitAttempts";
import {
  afterSteer,
  type Book,
  checkedBook,
  confirmsMode,
  finishCall,
  forgetBook,
  holding,
  keepUnsent,
  latest,
  localBook,
  type Recovery,
  type Result,
  read,
  receiptCopy,
  removeSubmissions,
  reserveCall,
  type Sent,
  type Stop,
  type Submission,
  sameWay,
  sharedBook,
  takeReturn,
  textHash,
  write,
} from "./submitBook";
import type { SendHow } from "./useSend";

export { subscribeSubmissions } from "./submitAttempts";
export { pendingText, type Submission, submitTasks, textHash, unknownRequests } from "./submitBook";

/**
 * The unanswered numbers this window asked with. Another window that sees one arrive forgets it
 * in the shared store, while the draft of this window still has to be emptied.
 */
const mine = new Map<string, Sent>();
/** The text and the version of the draft each of them first went out from. */
const firstSent = new Map<string, { text: string; version: number }>();
/** The instructions this window asked to take back: only it puts their text into a draft by itself. */
const asked = new Map<string, string | undefined>();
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
export const outAs = (task: string, key: string, book = read()) => heldFor(book, task, textHash(key))?.requestId;

export function submission(task: string, key: string, how: SendHow): Submission {
  const saved = checkedBook();
  const book = saved ?? localBook();
  const hash = textHash(key);
  const sent = heldFor(book, task, hash) ?? { task, hash, how, requestId: crypto.randomUUID() };
  if (!book.sent.some((entry) => entry.requestId === sent.requestId))
    write(saved, { ...book, sent: latest([...book.sent, sent]) });
  mine.set(sent.requestId, sent);
  return { requestId: sent.requestId, how: sent.how };
}

/** The daemon answered this number. */
export function settled(requestId: string): void {
  mine.delete(requestId);
  firstSent.delete(requestId);
  const saved = checkedBook();
  const book = saved ?? localBook();
  const sent = book.sent.filter((entry) => entry.requestId !== requestId);
  if (sent.length !== book.sent.length) write(saved, { ...book, sent });
}

/** Of a task in which nothing is sent again. */
export function forgetNumbers(task: string, book: Book): void {
  for (const [requestId, sent] of mine) {
    if (sent.task !== task) continue;
    mine.delete(requestId);
    firstSent.delete(requestId);
  }
  const sent = book.sent.filter((entry) => entry.task !== task);
  if (sent.length !== book.sent.length) write(book, { ...book, sent });
}

function consume(task: string, parts?: SentParts, first?: { text: string; version: number }, stamp?: string) {
  const clear = () =>
    first ? takeSent(task, first.text, first.version, stamp) : acknowledgeInput(task, stamp) !== false;
  return parts ? settleParts(task, parts, clear) : clear();
}

/** Of the numbers the daemon was seen to have, those remembered here. They are forgotten. `first`: sent from here. */
export function known(
  task: string,
  ids: string[],
  waitForDraft?: () => void,
): { requestId: string; hash: string; parts?: SentParts; first?: { text: string; version: number } }[] {
  const book = checkedBook();
  if (!book) return [];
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
  if (sent.length !== book.sent.length) write(book, { ...book, sent });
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
  notSent?: true,
): boolean {
  return saveReturn(task, { instruction, text, command, images, owner, notSent }, checkedBook());
}

export function saveReturn(task: string, copy: Recovery, saved: Book | undefined) {
  const { instruction, owner } = copy;
  if (wasDeleted(task) || (owner && !saved)) return false;
  const book = saved ?? localBook();
  if (!owner && book.back.some((row) => row.task === task && row.instruction === instruction && row.owner)) return true;
  const back = book.back.filter((entry) => entry.task !== task || entry.instruction !== instruction);
  if (!write(saved, { ...book, back: [...back, { task, ...copy }] }, !!owner) && owner) return false;
  asked.set(instruction, owner);
  return true;
}

export const askedHere = ({ instruction, owner }: Recovery) =>
  asked.has(instruction) && asked.get(instruction) === owner;
export const checkReturn = (instruction: string) => asked.delete(instruction);

/** Takes the text out. */
export function returned(task: string, instruction: string, by?: "submission" | Recovery, book = checkedBook()) {
  const taken = book && takeReturn(book, task, instruction, by);
  if (taken) asked.delete(instruction);
  return taken;
}

/** The texts of this task that are still on their way. */
export function returns(task: string, { back, sent, stops } = read()): Recovery[] {
  const rows = back.filter((entry) => entry.task === task);
  const copies: Pick<Sent, "requestId" | "copy" | "outcome" | "unresolved">[] = sent.filter(
    (entry) => entry.task === task && entry.copy,
  );
  // A stop has no outstanding submission. Matching words in the editor
  // cannot stand in for the saved images when the window is reopened.
  for (const stop of stops ?? [])
    if (stop.task === task && stop.copy) copies.push({ requestId: stop.key, copy: stop.copy, unresolved: 0 });
  if (copies.length) {
    const now = checkedDraft(task)?.trim();
    for (const entry of copies) {
      const { requestId, unresolved } = entry;
      const copy = receiptCopy(entry);
      if (!copy || rows.some((row) => row.instruction === requestId)) continue;
      if (now !== undefined && covered(now, copy.text) && (unresolved !== 0 || savedCopy(task, copy))) continue;
      rows.push({ ...copy, task, instruction: requestId });
    }
  }
  return rows.map(({ task: _, stopHash: _hash, ...row }) => row);
}

/** Takes away the requests and the texts of these tasks. Their records were deleted. */
export function dropSubmits(tasks: ReadonlySet<string>): void {
  for (const { task, requestId } of [...mine.values()]) {
    if (!tasks.has(task)) continue;
    mine.delete(requestId);
    firstSent.delete(requestId);
  }
  void writing(() => {
    for (const row of activeAttempts(true)) if (tasks.has(row.task)) stopAttempt(row.id);
    const book = checkedBook();
    if (!book) return;
    for (const { task, instruction } of book.back) if (tasks.has(task)) asked.delete(instruction);
    removeSubmissions(book, tasks);
  });
}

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
  lateText?: string;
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
    lateText: draft.late && content.type === "command" ? contentKey(withParts(task, plain(draft))) : undefined,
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
  submitted?: string,
  book?: Book,
): Kept | undefined {
  if (requestId !== undefined) feed.missed(requestId);
  // A composing syllable may be cancelled. Keep a separate recovery row until it settles.
  const checked = composingDrafts.has(feed.id) ? undefined : checkedDraft(feed.id);
  const now = checked?.trim();
  const command = content.type === "command" ? content.name : undefined;
  const images = content.type === "text" ? content.images : undefined;
  if (now !== undefined && covered(now, text)) {
    if (!requestId && submitted && !savedCopy(feed.id, { text, command, images })) return "separate";
    return undefined;
  }
  if (requestId === undefined && checked !== undefined) {
    intoDraft(feed.id, text, command, images, checked);
    if (!submitted || (sharedDraft(feed.id) === "same" && persistedImages(feed.id, images ?? [])))
      return now ? "behind" : undefined;
  }
  if (
    requestId &&
    (checked !== undefined || book) &&
    (book ?? read()).sent.some((row) => row.requestId === requestId && row.copy)
  ) {
    if (!asked.has(requestId)) asked.set(requestId, undefined);
    return "listed";
  }
  // The caller already owns the receipt or interrupt copy.
  if (!requestId && submitted) return "separate";
  returning(feed.id, requestId ?? crypto.randomUUID(), text, command, images);
  return "listed";
}

/**
 * Sends what was taken from the draft of the task, and takes it out of the draft unless that was changed since. What
 * the app put behind it meanwhile stays. Answers how it went out, or why it did not: the text is kept then.
 * `undefined`: the user cancelled.
 */
export async function post(
  feed: Pick<Feed, "id" | "missed"> & Partial<Pick<Feed, "conversation">>,
  { version, ...out }: Outgoing,
  how: SendHow,
  call: (
    request: Pick<SubmitInstruction, "requestId" | "content" | "how">,
    during: (rpc: () => Promise<QueuedInstruction>) => Promise<QueuedInstruction>,
  ) => Promise<QueuedInstruction | undefined>,
  afterStop?: Stop,
): Promise<{ how: SendHow } | { notice: Notice } | undefined> {
  const { content } = out;
  const task = feed.id;
  const hash = textHash(contentKey(content));
  const blocked = (why: "checking" | "storage", book: Book) => {
    const prior = heldFor(book, task, hash, out.parts);
    const id = prior?.unresolved === 0 ? undefined : prior?.requestId;
    return { notice: { why, kept: keep(feed, out, id, afterStop?.copy && afterStop.key, book) } };
  };
  const prepare = () => {
    const shared = sharedDraft(task);
    const book = checkedBook();
    if (shared === "storage" || !book || unsavedParts(task)) {
      // Only a still-held interrupt can authorize putting older words back.
      const held = afterStop && (book ?? checkedBook());
      if (afterStop && held && holding(held, afterStop)) return blocked("storage", held);
      return { notice: { why: "storage" as const } };
    }
    if (afterStop && !holding(book, afterStop)) return { notice: { why: "changed" as const } };
    if (shared !== "same" || composingDrafts.has(task) || !sameSnapshot(task, out, version, !!afterStop))
      return { notice: { why: "changed" as const } };
    const plainId = out.lateText && outAs(task, out.lateText, book);
    if (plainId) return { notice: { why: "uncertain" as const, requestId: plainId } };
    const draft = draftOf(task);
    const before = { stamp: out.stamp, stop: afterStop?.key };
    const command = content.type === "command" && draft.late ? content.name : undefined;
    if (draft.version === version && (command || (draft.text && !out.stamp))) {
      // Stamp legacy drafts before recording their number. A late command
      // must also survive a reload before the command list arrives.
      if (command) useDrafts.getState().write(task, draft.text, { name: command, origin: draft.origin });
      else useDrafts.getState().set(task, draft.text);
      version = draftOf(task).version;
      out.stamp = stampOf(task);
      if (sharedDraft(task) !== "same") return blocked("storage", book);
    }
    const active = activeAttempts();
    if (out.parts && checking(task, { ...out, version }, active)) {
      changed();
      return blocked("checking", book);
    }
    const held = heldFor(book, task, hash, out.parts, active);
    // Even a cancelled confirmation or an expired steer keeps its number.
    const prior = held?.unresolved === 0 || afterSteer(held, how, feed) ? undefined : held;
    // The other window could have cancelled without being able to save it.
    if ((prior?.inFlight || prior?.ways) && !sameWay(prior.how, how))
      return { notice: { why: "uncertain" as const, requestId: prior.requestId } };
    const sent: Sent = {
      ...(prior ?? {
        task,
        hash,
        how,
        stamp: out.stamp,
        parts: out.parts,
        requestId: held?.requestId ?? crypto.randomUUID(),
      }),
      copy: {
        text: out.text,
        command: content.type === "command" ? content.name : undefined,
        images: out.parts?.images.length ? out.parts.images : undefined,
      },
    };
    const running = reserveCall(book, sent, active, before);
    if (!running) return blocked("storage", book);
    mine.set(sent.requestId, sent);
    if (!prior) firstSent.set(sent.requestId, { text: out.text, version });
    return { sent, running, prior, held, first: firstSent.get(sent.requestId) };
  };
  const prepared = await writing(prepare);
  if (!prepared) return { notice: { why: "storage" } };
  if (prepared.notice) return { notice: prepared.notice };
  const { sent, prior, first } = prepared;
  let running: ReturnType<typeof reserveCall> = prepared.running;
  const { requestId, parts: sentParts } = sent;
  const anew = !!prior && first?.version !== version;
  const finish = (result: Result, book?: Book | null) => {
    const status = finishCall(running, result, book);
    if (result === "answered" && !asked.get(requestId)) asked.delete(requestId);
    // A cancelled call has no unanswered request of its own. A peer may
    // later settle the shared number without notifying this window.
    if (result !== "lost" || status === "settled") {
      mine.delete(requestId);
      firstSent.delete(requestId);
    }
    running = undefined;
    return status;
  };
  let interrupted = false;
  // A question is an answer to the RPC. Its dialog may be left open indefinitely.
  const during = async (rpc: () => Promise<QueuedInstruction>) => {
    if (interrupted) throw new Blocked("storage");
    if (!running) {
      running = await writing(() => {
        const saved = sharedBook();
        const shared = sharedDraft(task);
        if (unsavedParts(task) || !saved || shared === "storage") throw new Blocked("storage");
        // A peer may have sent and cleared this draft while the question was open.
        // A stale confirmation must never put those words back into the editor.
        if (shared !== "same" || composingDrafts.has(task) || !sameSnapshot(task, out, version))
          throw new Blocked("changed");
        const current = read(saved);
        const live = activeAttempts();
        const retry = heldFor(current, task, hash, out.parts, live);
        if (checking(task, { ...out, version }, live) || !confirmsMode(sent, retry, prepared.held, feed))
          throw new Blocked("checking");
        const resumed = reserveCall(current, sent, live);
        if (resumed) {
          mine.set(requestId, sent);
          if (first) firstSent.set(requestId, first);
        }
        return resumed;
      });
      if (!running) throw new Blocked("storage");
    }
    try {
      return await rpc();
    } catch (error) {
      if (asksAgain(error)) {
        const closed = await writing(() => finish("cancel"));
        if (!closed) {
          // No lock means the earlier call is still recorded.
          interrupted = true;
          mine.delete(requestId);
          firstSent.delete(requestId);
          throw new Blocked("storage");
        }
      }
      throw error;
    }
  };
  const way: SubmitInstruction["how"] =
    typeof sent.how === "string" ? { type: sent.how } : { type: "steer", turn: sent.how.steer };
  try {
    const row = await call({ requestId, content, how: way }, during);
    if (!row) {
      await writing(() => {
        finish("cancel");
        const pending = checkedBook()?.sent.find((row) => row.requestId === requestId);
        if (!pending) return;
        const kept = keep(feed, out, pending.unresolved ? requestId : undefined, requestId);
        if (kept === "separate") keepUnsent(requestId, "cancel");
        else if (pending.unresolved === 0 && kept !== "listed") returned(task, requestId, "submission");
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
      const book = checkedBook();
      const uncertain = { notice: { why: "uncertain", requestId } } as const;
      if (
        !book ||
        (why !== "withdrawn" &&
          !consume(task, sentParts, why ? undefined : original, sentParts ? sent.stamp : out.stamp))
      ) {
        finish("lost", book ?? null);
        return uncertain;
      }
      const answered = finish("answered", book);
      if (why) return { notice: { why, kept: keep(feed, out) } } as const;
      return answered === "settled" ? { how: sent.how } : uncertain;
    });
    return result ?? { notice: { why: "uncertain", requestId } };
  } catch (failed) {
    const result = await writing(() => {
      if (failed instanceof Blocked) {
        if (interrupted) finish("cancel");
        firstSent.delete(requestId);
        // The first call already reserved a copy. A peer can settle it even
        // between the failed recheck and this lock. Never create another copy.
        const why = failed.why;
        if (why === "storage" && returns(task).some((entry) => entry.instruction === requestId))
          return { notice: { why, kept: "listed" } } as const;
        return { notice: { why } };
      }
      const why = asRpcError(failed);
      const lost = unanswered(why);
      const status = finish(lost ? "lost" : "refused");
      if (status === "settled") return { how: sent.how };
      // A question already finished this call. An unreadable receipt cannot rule out an earlier one.
      const saved = !status && !lost ? checkedBook() : undefined;
      const pending =
        lost ||
        status === "pending" ||
        (!status && (!saved || saved.sent.some((s) => s.requestId === requestId && s.unresolved)));
      const kept = keep(feed, out, pending ? requestId : undefined, requestId);
      if (kept === "separate") keepUnsent(requestId, "refused");
      else if (!pending) {
        settled(requestId);
        if (kept !== "listed") returned(task, requestId, "submission");
      }
      if (pending && !lost) return { notice: { why, requestId, kept, pendingAfterRefusal: true } } as const;
      return { notice: { why, requestId, kept } };
    });
    return result ?? { notice: { why: "uncertain", requestId } };
  } finally {
    // Even when the response cannot be recorded, this caller no longer owns a live upload.
    if (running?.attempt) {
      stopAttempt(running.attempt.id);
      changed();
    }
  }
}
