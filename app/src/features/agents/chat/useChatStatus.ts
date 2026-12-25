import { replaceEqualDeep } from "@tanstack/react-query";
import { useCallback, useRef, useSyncExternalStore } from "react";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import { usePageVisible } from "../../../shell/visibility";
import { draftOf, useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import { type ChatStatus, chatStatus } from "./chatStatus";
import type { Feed } from "./feed";
import { partsOf } from "./parts/parts";
import { partsStatus, subscribeParts, written } from "./parts/status";
import { isOutAsText } from "./submission";
import { useConversation } from "./useFeed";

/** Whichever was read first, the list of tasks or the conversation: the daemon writes both at once. */
export const hasFailed = ({ state }: AgentTask, chat?: ChatConversation) => state === "failed" || !!chat?.failure;

/** Since when the tool is waited for, by the clock of the daemon: time alone can change the answer then. */
const waits = ({ stopping, compacting, sending, pending }: ChatConversation) =>
  [stopping, compacting, sending, ...pending.map(({ state, atMs }) => (state === "asked" ? atMs : null))].filter(
    (since) => since !== null,
  );
const measured = (chat: ChatConversation) => waits(chat).length > 0;

/**
 * When this window first saw each of them, by its own clock: the daemon's may be ahead or behind. One for every part of
 * the screen, and the same after a look at another tab.
 */
const seen = new WeakMap<Feed, ReadonlyMap<number, number>>();
function waitedFor(feed: Feed, chat: ChatConversation, now = Date.now()) {
  const before = seen.get(feed);
  const first = new Map(waits(chat).map((since) => [since, before?.get(since) ?? now]));
  seen.set(feed, first);
  return (since: number) => now - (first.get(since) ?? now);
}

/** What can be done now. The same object while the answer is the same, so that no second draws anything again. */
export function useChatStatus(feed: Feed, task: AgentTask): ChatStatus {
  const { id } = task;
  const visible = usePageVisible();
  const ticks = !!useConversation(feed, measured) && visible;
  const held = useRef<ChatStatus>(undefined);
  const subscribe = useCallback(
    (run: () => void) => {
      const ends = [
        feed.subscribe("conversation", run),
        feed.subscribe("status", run),
        useDrafts.subscribe(run),
        subscribeParts(run),
      ];
      const timer = ticks ? setInterval(run, 1000) : undefined;
      return () => {
        clearInterval(timer);
        for (const end of ends) end();
      };
    },
    [feed, ticks],
  );
  return useSyncExternalStore(subscribe, () => {
    const chat = feed.conversation();
    const draft = draftOf(id);
    const next = chatStatus({
      closed: task.state === "closed",
      failed: hasFailed(task, chat),
      read: chat ? "ready" : feed.status().error ? "error" : "loading",
      chat,
      waited: chat ? waitedFor(feed, chat) : () => 0,
      text: written(id),
      parts: partsStatus(id),
      images: !!partsOf(id).images.length || !!partsOf(id).pending.length,
      command: draft.command !== undefined && !isOutAsText(id, draft),
    });
    held.current = replaceEqualDeep(held.current, next);
    return held.current;
  });
}
