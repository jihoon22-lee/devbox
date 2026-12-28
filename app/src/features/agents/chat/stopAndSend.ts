import { create } from "zustand";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { AgentsError, TaskRef } from "../../../rpc/gen/rpc";
import type { Seats } from "../delegation/SeatsDialog";
import { markSending, sharedDraft, stampOf, useSending } from "../detail/drafts";
import { writing } from "../detail/writing";
import { contentKey } from "./content";
import type { Feed } from "./feed";
import { canPost, written } from "./parts/status";
import { keep, type Outgoing, outAs, outgoing, post, unsentText, withKept } from "./submission";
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
      if (state === "storage") return;
      if (state !== "same" || stampOf(task) !== draft.stamp) return "changed" as const;
      return watchStop(task, draft.stamp, textHash(key));
    });
    if (!held || held === "changed") {
      last = { running: false, message: unsentText({ why: held ?? "storage" }) };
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
        const { why } = notice;
        last =
          typeof why !== "string" && why.code === "agents.seats_full" && why.detail
            ? { running: false, seats: why.detail as Seats }
            : { running: false, message: unsentText(notice), requestId: notice.requestId };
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
    if (last.message === UNCONFIRMED || last.message === NOT_SENT) {
      // Another window may have reserved the same text meanwhile, out of the draft that they share.
      const reserved = feed
        .conversation()
        ?.queue.items.some(({ id, content }) => !listed.has(id) && contentKey(content) === key);
      // It was not sent now, but may have been before.
      if (!reserved) {
        const recovered = await writing(() => {
          // Recheck a transient failure here, before releasing the only marker.
          const book = checkedBook() ?? checkedBook();
          if (!book) return;
          if (stop && !holding(book, stop)) return { kept: undefined };
          return { kept: keep(feed, draft, outAs(task, key, book), undefined, book) };
        });
        if (!recovered) stop = undefined;
        last = { running: false, message: withKept(last.message, recovered?.kept) };
      }
    }
    const held = stop;
    if (held) await writing(() => releaseStop(held));
    release();
    markSending(task, false);
    put(task, last);
  }
}
