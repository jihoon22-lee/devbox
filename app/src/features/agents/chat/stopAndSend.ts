import { create } from "zustand";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { AgentsError, TaskRef } from "../../../rpc/gen/rpc";
import type { Seats } from "../delegation/SeatsDialog";
import { checkedDrafts } from "../detail/draftStorage";
import { composingDrafts, draftOf, markSending, sharedDraft, stampOf, useDrafts, useSending } from "../detail/drafts";
import { writing } from "../detail/writing";
import { contentKey } from "./content";
import type { Feed } from "./feed";
import { persistedImages, unsavedParts } from "./parts/parts";
import { canPost, written } from "./parts/status";
import { covered, keep, type Outgoing, outAs, outgoing, post, sameSnapshot, unsentText, withKept } from "./submission";
import { checkedBook, holding, releaseStop, textHash, watchStop } from "./submitBook";

/** How long the answer may take to end. */
const WAIT_MS = 10_000;
const NOT_SENT = "답변은 중단했지만 지시는 보내지 않았습니다. 초안을 확인한 뒤 다시 보내세요.";
const UNCONFIRMED = "중단을 확인하지 못해 보내지 않았습니다. 지금 상태를 보고 다시 보내세요.";

interface Run {
  running: boolean;
  /** Why the last one did not send. */
  message?: string;
  seats?: Seats;
  /** The request that `message` is about, which may still have arrived. */
  requestId?: string;
  pendingAfterRefusal?: true;
  /** The instruction was taken and goes to the tool now. */
  sent?: boolean;
}
const IDLE: Run = { running: false };
/** One for each task, outside of any screen: a tab that is hidden stops nothing. */
const useRuns = create<{ byTask: Record<string, Run> }>(() => ({ byTask: {} }));
const put = (task: string, run: Run) => useRuns.setState(({ byTask }) => ({ byTask: { ...byTask, [task]: run } }));

export const useStopAndSend = (task: string): Run => useRuns(({ byTask }) => byTask[task] ?? IDLE);
export const lastRun = (task: string): Run => useRuns.getState().byTask[task] ?? IDLE;
/** Takes back what was said of the last one. With `requestId`: only if it was about that request. */
export function forgetMessage(task: string, requestId?: string): void {
  const run = lastRun(task);
  if (!run.running && (requestId === undefined || run.requestId === requestId)) put(task, IDLE);
}

/** True once `turn` is over and nothing is on its way to the tool. False: that cannot be told any more. */
function over(feed: Feed, generation: number, turn: string): Promise<boolean> {
  return new Promise((resolve) => {
    const look = () => {
      const now = feed.conversation();
      if (!now || now.generation !== generation || now.failure) end(false);
      else if (now.turn?.id !== turn && now.sending === null) end(true);
    };
    const leave = feed.subscribe("conversation", look);
    const timer = setTimeout(() => end(false), WAIT_MS);
    const end = (told: boolean) => {
      leave();
      clearTimeout(timer);
      resolve(told);
    };
    look();
  });
}

/**
 * Stops `turn`, and once it is over sends the draft as it was when this was called, once. The daemon stopped the
 * queue as it took the stop, so nothing else gets in between. Without a confirmed end nothing is sent, and the text
 * is kept.
 */
export async function stopAndSend(
  client: RpcClient,
  feed: Feed,
  turn: string,
  draft = outgoing(feed.id),
  recheck?: () => Promise<Outgoing | undefined>,
  confirmation?: { children: string[]; changed(running: TaskRef[]): void },
): Promise<void> {
  const task = feed.id;
  if (useSending.getState().keys[task]) return;
  put(task, IDLE);
  const generation = feed.conversation()?.generation;
  if (generation === undefined || !written(task)) return;

  if (!canPost(task, draft.content.type === "command", true)) return;
  const listed = new Set(feed.conversation()?.queue.items.map(({ id }) => id));
  put(task, { running: true });
  markSending(task, true);
  const release = feed.retain();
  const key = contentKey(draft.content);
  let stop: ReturnType<typeof watchStop>;
  let last: Run = { running: false, message: UNCONFIRMED };
  try {
    const held = await writing(() => {
      const state = sharedDraft(task);
      if (state === "storage" || unsavedParts(task)) return;
      // Attachment and quote changes do not advance the text stamp. Confirm the
      // same selection under the lock before stopping an answer we cannot resume.
      if (
        state !== "same" ||
        composingDrafts.has(task) ||
        !sameSnapshot(task, draft, draft.version) ||
        !canPost(task, draft.content.type === "command", true)
      )
        return "changed" as const;
      const { text, content } = draft;
      // A whole name such as /review can acquire its mark only at this
      // press. Preserve that choice before the first RPC, just as in post.
      if (content.type === "command" && draft.lateText) {
        const now = draftOf(task);
        if (now.version !== draft.version || now.command !== content.name || !now.late || composingDrafts.has(task))
          return "changed" as const;
        const book = checkedBook();
        if (!book) return;
        const requestId = outAs(task, draft.lateText, book);
        if (requestId) return { requestId };
        useDrafts.getState().write(task, now.text, { name: content.name, origin: now.origin });
        if (sharedDraft(task) !== "same") return;
        draft = { ...draft, stamp: stampOf(task), version: draftOf(task).version };
      }
      return watchStop(task, draft.stamp, textHash(key), {
        text,
        command: content.type === "command" ? content.name : undefined,
        images: content.type === "text" ? content.images : undefined,
      });
    });
    if (!held || held === "changed") {
      last = { running: false, message: unsentText({ why: held ?? "storage" }) };
      return;
    }
    if ("requestId" in held) {
      last = { running: false, message: unsentText({ why: "uncertain" }), requestId: held.requestId };
      return;
    }
    stop = held;
    await client.call("agents.interrupt", {
      id: task,
      generation,
      children: confirmation?.children ?? [],
      what: { type: "turn", turn },
    });
    if (await over(feed, generation, turn)) {
      last = { running: false, message: NOT_SENT };
      const checked = recheck ? await recheck() : draft;
      if (!checked) return;
      // The user confirmed the captured draft before the interrupt. An edit
      // made in this box while the tool was stopping stays for the next send.
      const done = await post(
        feed,
        checked,
        "send",
        (request) => client.call("agents.submit", { id: task, generation, ...request }),
        stop,
      );
      if (done && "notice" in done) {
        const { notice } = done;
        const { why, requestId, pendingAfterRefusal } = notice;
        last =
          typeof why !== "string" && why.code === "agents.seats_full" && why.detail
            ? { running: false, seats: why.detail as Seats }
            : { running: false, message: unsentText(notice), requestId, pendingAfterRefusal };
      } else last = { running: false, sent: !!done && done.how !== "queue" };
    }
  } catch (error) {
    if (confirmation && error instanceof RpcError && error.code === "agents.children_changed") {
      const { running } = error.detail as Extract<AgentsError, { code: "agents.children_changed" }>["detail"];
      last = IDLE;
      confirmation.changed(running);
    }
    // Otherwise the stop was refused or its answer was lost.
  } finally {
    const held = stop;
    if (held) {
      const failed = last.message === UNCONFIRMED || last.message === NOT_SENT;
      // Another window may have reserved the same words since this press.
      const reserved = feed
        .conversation()
        ?.queue.items.some(({ id, content }) => !listed.has(id) && contentKey(content) === key);
      // Without a fresh read we cannot rule out the earlier delivery.
      let pending = held.pending;
      const kept = await writing(() => {
        const book = checkedBook() ?? checkedBook();
        if (!book) return;
        if (pending && !book.sent.some((row) => row.requestId === pending && row.unresolved !== 0)) pending = undefined;
        const active = holding(book, held);
        const result =
          active && failed && !reserved ? keep(feed, draft, held.pending, held.copy && held.key, book) : undefined;
        // An edit in memory can disappear on close. Release an unsent copy
        // only once the saved draft has it or another window took it.
        if (active && held.copy && !reserved) {
          const saved = checkedDrafts();
          if (
            !saved ||
            composingDrafts.has(task) ||
            saved.inputs?.[task] !== undefined ||
            !covered((saved.text[task] ?? "").trim(), held.copy.text) ||
            (held.copy.images?.length && !persistedImages(task, held.copy.images))
          )
            return result;
        }
        releaseStop(held, book);
        return result;
      });
      if (failed && pending) {
        const stopped = last.message === UNCONFIRMED ? "중단을 확인하지 못했습니다." : "답변을 중단했습니다.";
        last = {
          running: false,
          requestId: pending,
          message: `${stopped} 이전 전송 ${unsentText({ why: "uncertain" })}`,
        };
      } else if (failed && last.message) last = { running: false, message: withKept(last.message, kept) };
    }
    release();
    markSending(task, false);
    put(task, last);
  }
}
