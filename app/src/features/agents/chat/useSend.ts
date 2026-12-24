import { type ReactNode, useEffect, useRef } from "react";
import type { ChatQueue } from "../../../rpc/gen/rpc";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useKept } from "../../../workbench/kept";
import { draftOf, markSending, useDrafts, useSending } from "../detail/drafts";
import { type AgentTask, ownWorktree } from "../model";
import { contentKey } from "./content";
import type { Feed } from "./feed";
import { useList } from "./listHandle";
import { forgetMessage, useStopAndSend } from "./stopAndSend";
import { known, type Notice, outgoing, post, textHash, unsentText, written } from "./submission";
import { useAskFirst } from "./useAskFirst";
import { useConversation, useDelivered } from "./useFeed";

/** Now, after the reservations, or into the answer that is being made. */
export type SendHow = "send" | "queue" | { steer: string };

/** Forgets the numbers the daemon is seen to have: those requests did arrive. */
function useArrived(
  task: string,
  queue: ChatQueue | undefined,
  delivered: ReadonlySet<string>,
  setNotice: (next: (now: Notice | undefined) => Notice | undefined) => void,
) {
  useEffect(() => {
    const ids = [...(queue?.items.map((item) => item.id) ?? []), ...delivered];
    for (const { requestId, hash } of known(task, ids)) {
      if (written(draftOf(task)).some((content) => textHash(contentKey(content)) === hash))
        useDrafts.getState().set(task, "");
      // What was said about the lost answer no longer holds.
      setNotice((now) => (now && now !== "withdrawn" && now.requestId === requestId ? undefined : now));
      forgetMessage(task, requestId);
    }
  }, [task, queue, delivered, setNotice]);
}

/** The one way a draft goes out, besides [중단하고 보내기]. Whether it may is what `chatStatus` says. */
export function useSend(
  feed: Feed,
  task: AgentTask,
): { send(how: SendHow): void; busy: boolean; refusal?: string; dialogs: ReactNode } {
  const { id } = task;
  const submit = useRpcMutation("agents.submit");
  const ask = useAskFirst();
  const list = useList();
  const { state } = useRpcSession();
  const queue = useConversation(feed, (now) => now.queue);
  const delivered = useDelivered(feed);
  // Kept by the pane, so that it is there after a look at another tab.
  const [notice, setNotice] = useKept<Notice | undefined>(`chat.notice:${id}`, undefined);
  // Outside this screen: after a look at another tab the same text is not offered again.
  const busy = useSending(({ keys }) => !!keys[id]);
  const { message } = useStopAndSend(id);
  useArrived(id, queue, delivered, setNotice);
  /** The task on screen, which may be another one by the time of an answer. */
  const shown = useRef(id);
  shown.current = id;

  const send = (how: SendHow) => {
    const generation = feed.conversation()?.generation;
    if (generation === undefined || state !== "ready" || useSending.getState().keys[id]) return;
    if (!draftOf(id).text.trim()) return;
    const draft = outgoing(id);
    // A name with nothing behind it got its mark only as this was pressed.
    if (typeof how === "object" && draft.content.type === "command") return;
    markSending(id, true);
    setNotice(undefined);
    forgetMessage(id);
    // Awaited: callbacks given to `mutate` are not called once the tab is hidden.
    void (async () => {
      const done = await post(id, draft, how, (request) =>
        ask.run(
          "보내기",
          (answers) => submit.mutateAsync({ id, generation, ...request, ...answers }),
          ownWorktree(task),
        ),
      );
      markSending(id, false);
      if (!done) return;
      if ("notice" in done) return setNotice(done.notice);
      // Its row is at the end. One that waits in the queue has none yet.
      if (done.how !== "queue" && shown.current === id) list.toEnd();
    })();
  };
  return { send, busy, refusal: notice ? unsentText(notice) : message, dialogs: ask.dialogs };
}
