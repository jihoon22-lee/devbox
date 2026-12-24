import { replaceEqualDeep } from "@tanstack/react-query";
import { useCallback, useRef, useSyncExternalStore } from "react";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import { usePageVisible } from "../../../shell/visibility";
import { draftOf, useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import { type ChatStatus, chatStatus } from "./chatStatus";
import type { Feed } from "./feed";
import { isOutAsText } from "./submission";
import { useConversation } from "./useFeed";

/** Whichever was read first, the list of tasks or the conversation: the daemon writes both at once. */
export const hasFailed = ({ state }: AgentTask, chat?: ChatConversation) => state === "failed" || !!chat?.failure;

/** Whether time alone can change the answer. */
const measured = ({ stopping, compacting, sending, pending }: ChatConversation) =>
  stopping !== null || compacting !== null || sending !== null || pending.some(({ state }) => state === "asked");

/** What can be done now. The same object while the answer is the same, so that no second draws anything again. */
export function useChatStatus(feed: Feed, task: AgentTask): ChatStatus {
  const { id } = task;
  const visible = usePageVisible();
  const ticks = !!useConversation(feed, measured) && visible;
  const held = useRef<ChatStatus>(undefined);
  const subscribe = useCallback(
    (run: () => void) => {
      const ends = [feed.subscribe("conversation", run), feed.subscribe("status", run), useDrafts.subscribe(run)];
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
      now: Date.now(),
      text: !!draft.text.trim(),
      command: draft.command !== undefined && !isOutAsText(id, draft),
    });
    held.current = replaceEqualDeep(held.current, next);
    return held.current;
  });
}
