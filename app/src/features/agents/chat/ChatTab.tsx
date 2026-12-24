import { type KeyboardEvent, type ReactNode, useCallback, useMemo, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { appendLast, useDrafts } from "../detail/drafts";
import { type AgentTask, toolLabel } from "../model";
import s from "./Chat.module.css";
import { ChatList } from "./ChatList";
import { Composer } from "./Composer";
import type { Feed } from "./feed";
import { ListProvider } from "./listHandle";
import { OpenedContext, openedOf } from "./opened";
import { QueueList } from "./QueueList";
import { AnsweringContext } from "./RequestCard";
import { RequestedLine } from "./RequestedLine";
import { RequestLine } from "./RequestLine";
import { StatusLine } from "./StatusLine";
import { StillRunning } from "./StillRunning";
import { ToComposerContext } from "./toComposer";
import { useConversation, useFeed } from "./useFeed";

/** The permission the tool says it works with. */
function PermissionLine({ feed }: { feed: Feed }) {
  const reported = useConversation(feed, (now) => now.reported);
  const choices = useConversation(feed, (now) => now.permissions);
  const permission = reported?.permission;
  if (!permission) return null;
  const name = choices?.find((choice) => choice.value === permission.value)?.label;
  return <p className={s.permission}>{name ? `권한: ${name} · ${permission.detail}` : `권한: ${permission.detail}`}</p>;
}

export function ChatTab({
  task,
  focusRequest,
  popout,
}: {
  task: AgentTask;
  focusRequest?: number;
  popout?: boolean;
}): ReactNode {
  // Read by the parts themselves: nothing of the conversation draws this whole tab again.
  const feed = useFeed(task.id);
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  const closed = task.state === "closed";
  /** How often something here led to the composer. */
  const [composed, setComposed] = useState(0);
  const toComposer = useCallback(() => setComposed((count) => count + 1), []);
  const compose = useCallback(
    (text: string) => {
      const drafts = useDrafts.getState();
      drafts.set(task.id, appendLast(drafts.text[task.id] ?? "", text));
      toComposer();
    },
    [task.id, toComposer],
  );
  const answering = useMemo(
    () => (closed ? undefined : { task: task.id, feed, compose }),
    [closed, task.id, feed, compose],
  );
  const leaveList = (event: KeyboardEvent) => {
    if (closed || event.key !== "Escape" || event.defaultPrevented) return;
    // This one ends a composition.
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (!(event.target as Element).closest('[role="log"]')) return;
    event.preventDefault();
    toComposer();
  };
  return (
    <div className={s.chat} data-chat={task.id} onKeyDown={leaveList}>
      <ListProvider>
        <PermissionLine feed={feed} />
        <RequestedLine feed={feed} />
        <OpenedContext.Provider value={openedOf(task.id)}>
          <AnsweringContext.Provider value={answering}>
            <ChatList key={task.id} feed={feed} task={task} popout={popout} />
          </AnsweringContext.Provider>
          {!closed && <StillRunning feed={feed} tool={toolLabel(profiles, task.profile)} />}
        </OpenedContext.Provider>
        <ToComposerContext.Provider value={toComposer}>
          <StatusLine task={task} feed={feed} popout={popout} />
          {/* A closed task answers anything with `bad_state`. */}
          {!closed && (
            <>
              <QueueList task={task} feed={feed} />
              <RequestLine task={task} feed={feed} />
              <Composer
                task={task}
                feed={feed}
                focusRequest={focusRequest === undefined && !composed ? undefined : (focusRequest ?? 0) + composed}
                popout={popout}
              />
            </>
          )}
        </ToComposerContext.Provider>
      </ListProvider>
    </div>
  );
}
