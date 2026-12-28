import { createElement, type ReactNode, useEffect, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import type { ChatQueue, TaskRef } from "../../../rpc/gen/rpc";
import { useRpc } from "../../../rpc/RpcProvider";
import { useKept } from "../../../workbench/kept";
import { SeatsDialog } from "../delegation/SeatsDialog";
import { markSending, useDrafts, useSending } from "../detail/drafts";
import { writing } from "../detail/writing";
import { type AgentTask, ownWorktree } from "../model";
import { useQuoteCheck } from "../quotes/useQuoteCheck";
import { contentKey } from "./content";
import type { Feed } from "./feed";
import { useList } from "./listHandle";
import { forgetMessage, lastRun, stopAndSend, useStopAndSend } from "./stopAndSend";
import {
  known,
  type Notice,
  type Outgoing,
  pendingText,
  post,
  returned,
  subscribeSubmissions,
  unknownRequests,
  unsentText,
} from "./submission";
import { type FirstAnswers, useAskFirst } from "./useAskFirst";
import { useConversation, useDelivered, useFates } from "./useFeed";

/** Now, after the reservations, or into the answer that is being made. */
export type SendHow = "send" | "queue" | { steer: string };

/**
 * Forgets the numbers the daemon is seen to have, and the texts kept for them: those requests did arrive. Not while a
 * send is on its way: its answer says what becomes of the draft, which may begin with what is seen.
 */
function useArrived(
  task: string,
  queue: ChatQueue | undefined,
  delivered: ReadonlySet<string>,
  onItsWay: boolean,
  setNotice: (next: (now: Notice | undefined) => Notice | undefined) => void,
) {
  useEffect(() => {
    if (onItsWay) return;
    const ids = [...(queue?.items.map((item) => item.id) ?? []), ...delivered];
    if (!ids.length) return;
    let waiting = false;
    const settle = () =>
      void writing(() => {
        if (useSending.getState().keys[task]) return;
        waiting = false;
        for (const { requestId } of known(task, ids, () => {
          waiting = true;
        })) {
          returned(task, requestId, "submission");
          // What was said about the lost answer no longer holds.
          setNotice((now) => (now?.requestId === requestId ? undefined : now));
          forgetMessage(task, requestId);
        }
        // A peer may already have settled the receipt. Arrival alone can
        // dismiss a pending refusal, never consume a draft or recovery copy.
        const arrived = (notice: Pick<Notice, "pendingAfterRefusal" | "requestId">) =>
          notice.pendingAfterRefusal && notice.requestId && ids.includes(notice.requestId);
        setNotice((now) => (now && arrived(now) ? undefined : now));
        const run = lastRun(task);
        if (arrived(run)) forgetMessage(task, run.requestId);
      });
    settle();
    return useDrafts.subscribe((now, before) => {
      if (waiting && (now.stamps[task] !== before.stamps[task] || now.text[task] !== before.text[task]))
        queueMicrotask(settle);
    });
  }, [task, queue, delivered, onItsWay, setNotice]);
}

function useUncertain(feed: Feed) {
  const pending = useSyncExternalStore(subscribeSubmissions, () => unknownRequests(feed.id).join(","));
  const ids = pending ? pending.split(",") : [];
  const fates = useFates(feed, ids);
  // On expiry in another window, start a fresh read while showing the warning.
  useLayoutEffect(() => {
    if (!pending) return;
    for (const id of pending.split(",")) {
      if (feed.gone(id) === "unsure") feed.missed(id);
    }
  }, [feed, pending]);
  return fates.some((fate) => fate === "unsure" || fate === "reading");
}

/**
 * The ways a draft goes out. Whether it may is what `chatStatus` says. `refusal` is of the last press, whichever way
 * it was: each one starts without what was said before.
 */
export function useSend(
  feed: Feed,
  task: AgentTask,
): {
  send(how: SendHow): void;
  /** [중단하고 보내기], once the user has agreed. */
  stopFirst(turn: string, children: string[], changed: (running: TaskRef[]) => void): void;
  busy: boolean;
  review: ReturnType<typeof useQuoteCheck>;
  /** Of `busy`: which way was pressed. */
  sending?: SendHow;
  uncertain: boolean;
  refusal?: string;
  dialogs: ReactNode;
} {
  const { id } = task;
  const client = useRpc();
  const ask = useAskFirst();
  const list = useList();
  const queue = useConversation(feed, (now) => now.queue);
  const delivered = useDelivered(feed);
  // Kept by the pane, so that it is there after a look at another tab.
  const [notice, setNotice] = useKept<Notice | undefined>(`chat.notice:${id}`, undefined);
  // Outside this screen: after a look at another tab the same text is not offered again.
  const busy = useSending(({ keys }) => !!keys[id]);
  const [sending, setSending] = useKept<SendHow | undefined>(`chat.sending:${id}`, undefined);
  const { message, seats } = useStopAndSend(id);
  useArrived(id, queue, delivered, busy, setNotice);
  const uncertain = useUncertain(feed);
  const verifyText = useSyncExternalStore(subscribeSubmissions, () => pendingText(id));
  /** The task on screen, which may be another one by the time of an answer. */
  const shown = useRef(id);
  shown.current = id;

  const begin = () => {
    setNotice(undefined);
    forgetMessage(id);
  };
  const review = useQuoteCheck(feed, uncertain);
  const stopFirst = (turn: string, children: string[], changed: (running: TaskRef[]) => void) =>
    review.check({ stop: turn }, async (draft, _, recheck) => {
      begin();
      await stopAndSend(client, feed, turn, draft, recheck, { children, changed });
      if (lastRun(id).sent && shown.current === id) list.toEnd();
    });
  const send = (how: SendHow) =>
    review.check(how, async (draft, generation, recheck) => {
      markSending(id, true);
      setSending(how);
      begin();
      try {
        // Only a changed instruction needs a new request number. Keep the answers about this task.
        let next: Outgoing | undefined = draft;
        let confirmed: FirstAnswers = {};
        while (next) {
          const current: Outgoing = next;
          next = undefined;
          const done = await post(feed, current, how, (request, during) =>
            ask.run(
              "보내기",
              async (answers) => {
                if (recheck && (answers.stopRunning || answers.trust)) {
                  const fresh = await recheck();
                  if (!fresh) return;
                  if (contentKey(fresh.content) !== contentKey(current.content)) {
                    next = fresh;
                    confirmed = { ...confirmed, ...answers };
                    return;
                  }
                }
                return during(() =>
                  client.call("agents.submit", { id, generation, ...request, ...confirmed, ...answers }),
                );
              },
              ownWorktree(task),
            ),
          );
          if (!done) continue;
          if ("notice" in done) return setNotice(done.notice);
          if (done.how !== "queue" && shown.current === id) list.toEnd();
        }
      } finally {
        markSending(id, false);
        setSending(undefined);
      }
    });
  return {
    send,
    stopFirst,
    busy: busy || review.reading || !!review.question,
    review,
    sending,
    uncertain,
    refusal:
      review.error ??
      (notice ? unsentText(notice) : message) ??
      (!busy && verifyText ? unsentText({ why: "uncertain" }) : undefined),
    dialogs: review.question
      ? null
      : seats
        ? createElement(SeatsDialog, { detail: seats, onClose: () => forgetMessage(id) })
        : ask.dialogs,
  };
}
