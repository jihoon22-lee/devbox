import { create } from "zustand";
import type { RpcClient } from "../../../rpc/client";
import { draftOf, markSending, putLast, useSending } from "../detail/drafts";
import { contentKey } from "./content";
import type { Feed } from "./feed";
import { type Outgoing, outAs, outgoing, post, returning, unsentText } from "./submission";

/** How long the answer may take to end. */
const WAIT_MS = 10_000;
const UNCONFIRMED = "중단을 확인하지 못해 보내지 않았습니다. 지금 상태를 보고 다시 보내세요.";
const MAYBE = "앞의 지시를 보냈는지 확인하지 못했습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";

interface Run {
  running: boolean;
  /** Why the last one did not send. */
  message?: string;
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
 * Keeps a text that was not seen to go, unless the draft, which could be changed meanwhile, still has it. It is
 * added there only if it certainly did not go: with no answer to it, the queue's list has it and says so.
 * Answers whether that is so.
 */
function keep(task: string, { content, text }: Outgoing): boolean {
  const now = draftOf(task).text.trim();
  if (now.startsWith(text) || now.endsWith(text)) return false;
  const requestId = outAs(task, contentKey(content));
  if (requestId === undefined) putLast(task, text);
  else returning(task, requestId, text);
  return requestId !== undefined;
}

/**
 * Stops `turn`, and once it is over sends the draft as it was when this was called, once. The daemon stopped the
 * queue as it took the stop, so nothing else gets in between. Without a confirmed end nothing is sent, and the text
 * is kept.
 */
export async function stopAndSend(client: RpcClient, feed: Feed, turn: string): Promise<void> {
  const task = feed.id;
  if (useSending.getState().keys[task]) return;
  put(task, IDLE);
  const generation = feed.conversation()?.generation;
  if (generation === undefined || !draftOf(task).text.trim()) return;
  const draft = outgoing(task);
  put(task, { running: true });
  markSending(task, true);
  const release = feed.retain();
  let last: Run = { running: false, message: UNCONFIRMED };
  try {
    await client.call("agents.interrupt", { id: task, generation, what: { type: "turn", turn } });
    if (await over(feed, generation, turn)) {
      const done = await post(task, draft, "send", (request) =>
        client.call("agents.submit", { id: task, generation, ...request }),
      );
      if (done && "notice" in done) {
        const { notice } = done;
        const requestId = notice === "withdrawn" ? undefined : notice.requestId;
        last = { running: false, message: unsentText(notice), requestId };
      } else last = { running: false, sent: done?.how !== "queue" };
    }
  } catch {
    // The stop was refused or its answer was lost.
  } finally {
    // `requestId`: only an instruction that was sent has one, so its own answer is what is missing.
    if (last.message !== undefined && keep(task, draft) && last.requestId !== undefined) last.message = MAYBE;
    release();
    markSending(task, false);
    put(task, last);
  }
}
