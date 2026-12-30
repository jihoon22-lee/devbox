import { type KeyboardEvent, type ReactNode, useCallback, useEffect, useMemo, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { ChildrenStrip } from "../delegation/ChildrenStrip";
import { DelegationDialog } from "../delegation/DelegationDialog";
import { NewsLine } from "../delegation/NewsLine";
import { useChildren } from "../delegation/useChildren";
import { putLast } from "../detail/drafts";
import { type AgentTask, isChat, toolLabel } from "../model";
import { Announcer } from "./Announcer";
import s from "./Chat.module.css";
import { ChatHeader } from "./ChatHeader";
import { ChatList } from "./ChatList";
import { Composer } from "./Composer";
import type { Feed } from "./feed";
import { ListProvider } from "./listHandle";
import { OpenedContext, openedOf } from "./opened";
import { PastBar } from "./PastBar";
import p from "./parts/Parts.module.css";
import { useDropFiles } from "./parts/useDropFiles";
import { QueueList } from "./QueueList";
import { AnsweringContext } from "./RequestCard";
import { RequestedLine } from "./RequestedLine";
import { RequestLine } from "./RequestLine";
import { Spoken } from "./Spoken";
import { StatusLine } from "./StatusLine";
import { StillRunning } from "./StillRunning";
import { showFocused } from "./showFocused";
import { ToComposerContext } from "./toComposer";
import { shown } from "./unseen";
import { useConversation, useFeed } from "./useFeed";
import { useJumpTo } from "./useJumpTo";

/** In a `ListProvider`. */
function GoToFound({ feed }: { feed: Feed }): null {
  useJumpTo(feed);
  return null;
}

/** `whole`: a task that went on in a terminal is no conversation any more, and what it was can only be read. */
export function ChatTab({
  task: whole,
  onMoved,
  focusRequest,
  popout,
}: {
  task: AgentTask;
  onMoved?: () => void;
  /** A press outside the tab can predate the first import of this screen. */
  focusRequest?: () => boolean;
  popout?: boolean;
}): ReactNode {
  // Read by the parts themselves: nothing of the conversation draws this whole tab again.
  const task = useMemo(() => (isChat(whole) ? whole : { ...whole, state: "closed" as const }), [whole]);
  const feed = useFeed(task.id);
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  const drop = useDropFiles(task, feed);
  const closed = task.state === "closed";
  /** How often something here led to the composer. */
  const [composed, setComposed] = useState(0);
  const toComposer = useCallback(() => setComposed((count) => count + 1), []);
  useEffect(() => {
    if (focusRequest?.()) toComposer();
  }, [focusRequest, toComposer]);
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
    <div className={`${s.chat} ${p.pane}`} data-chat={task.id} onKeyDown={leaveList} {...drop.props}>
      {drop.over && <div className={p.drop}>여기에 놓으면 {shown(task.title)}에 넣습니다</div>}
      <Spoken>
        <ListProvider>
          <ToComposerContext.Provider value={toComposer}>
            {/* Whatever stands here gives way: the writing box under it is always in view. */}
            <div className={s.upper}>
              <ChatHeader onMoved={onMoved} feed={feed} task={task} popout={popout} />
              <RequestedLine feed={feed} />
              <GoToFound feed={feed} />
              <OpenedContext.Provider value={openedOf(task.id)}>
                <AnsweringContext.Provider value={answering}>
                  <ChatList key={task.id} feed={feed} task={whole} popout={popout} />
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
                    {!closed && <DelegatedTasks key={task.id} task={task} feed={feed} />}
                  </div>
                </div>
                {!closed && <RequestLine task={task} feed={feed} />}
              </div>
            </div>
            {closed ? (
              <>
                {!isChat(whole) && <p className={s.process}>터미널에서 이어서 한 부분은 이 기록에 없습니다.</p>}
                {whole.state === "closed" && <PastBar task={whole} />}
              </>
            ) : (
              <Composer task={task} feed={feed} focusRequest={composed || undefined} popout={popout} />
            )}
          </ToComposerContext.Provider>
        </ListProvider>
      </Spoken>
      <Announcer feed={feed} title={task.title} />
    </div>
  );
}

/** Keep child updates local so the timeline and writing box keep their place. */
function DelegatedTasks({ task, feed }: { task: AgentTask; feed: Feed }) {
  const [open, setOpen] = useState(false);
  const delegates = useConversation(feed, (chat) => chat.delegates);
  const data = useChildren(task.id, !!delegates);
  const chat = useConversation(feed, (chat) => (open ? chat : undefined));
  if (!data) return null;
  return (
    <>
      <ChildrenStrip task={task} onSettings={() => setOpen(true)}>
        {data}
      </ChildrenStrip>
      <NewsLine task={task}>{data}</NewsLine>
      {chat && <DelegationDialog of={{ task, chat }} onClose={() => setOpen(false)} />}
    </>
  );
}
