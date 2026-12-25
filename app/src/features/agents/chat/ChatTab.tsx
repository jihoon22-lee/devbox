import { type KeyboardEvent, type ReactNode, useCallback, useMemo, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { putLast } from "../detail/drafts";
import { type AgentTask, toolLabel } from "../model";
import { Announcer } from "./Announcer";
import s from "./Chat.module.css";
import { ChatHeader } from "./ChatHeader";
import { ChatList } from "./ChatList";
import { Composer } from "./Composer";
import { ListProvider } from "./listHandle";
import { OpenedContext, openedOf } from "./opened";
import { QueueList } from "./QueueList";
import { AnsweringContext } from "./RequestCard";
import { RequestedLine } from "./RequestedLine";
import { RequestLine } from "./RequestLine";
import { Spoken } from "./Spoken";
import { StatusLine } from "./StatusLine";
import { StillRunning } from "./StillRunning";
import { showFocused } from "./showFocused";
import { ToComposerContext } from "./toComposer";
import { useFeed } from "./useFeed";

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
      putLast(task.id, text);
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
      <Spoken>
        <ListProvider>
          <ToComposerContext.Provider value={toComposer}>
            {/* Whatever stands here gives way: the writing box under it is always in view. */}
            <div className={s.upper}>
              <ChatHeader feed={feed} task={task} popout={popout} />
              <RequestedLine feed={feed} />
              <OpenedContext.Provider value={openedOf(task.id)}>
                <AnsweringContext.Provider value={answering}>
                  <ChatList key={task.id} feed={feed} task={task} popout={popout} />
                </AnsweringContext.Provider>
              </OpenedContext.Provider>
              <div className={s.foot}>
                {/* A low pane scrolls these together: the outer box gives way, the inner one is as high as may be. */}
                <div className={s.between}>
                  <div onFocus={showFocused}>
                    {/* A closed task answers anything with `bad_state`. */}
                    {!closed && (
                      <OpenedContext.Provider value={openedOf(task.id)}>
                        <StillRunning feed={feed} tool={toolLabel(profiles, task.profile)} />
                      </OpenedContext.Provider>
                    )}
                    <StatusLine task={task} feed={feed} popout={popout} />
                    {!closed && <QueueList task={task} feed={feed} />}
                  </div>
                </div>
                {!closed && <RequestLine task={task} feed={feed} />}
              </div>
            </div>
            {!closed && (
              <Composer
                task={task}
                feed={feed}
                focusRequest={focusRequest === undefined && !composed ? undefined : (focusRequest ?? 0) + composed}
                popout={popout}
              />
            )}
          </ToComposerContext.Provider>
        </ListProvider>
      </Spoken>
      <Announcer feed={feed} title={task.title} />
    </div>
  );
}
