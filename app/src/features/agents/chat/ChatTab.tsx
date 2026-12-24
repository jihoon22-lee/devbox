import { type ReactNode, useCallback, useMemo, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { Button } from "../../../ui";
import { appendLast, useDrafts } from "../detail/drafts";
import { type AgentTask, toolLabel } from "../model";
import s from "./Chat.module.css";
import { ChatList, useList } from "./ChatList";
import { Composer } from "./Composer";
import type { Feed } from "./feed";
import { ListProvider } from "./listHandle";
import { OpenedContext, openedOf } from "./opened";
import { ProcessLine } from "./ProcessLine";
import { QueueList } from "./QueueList";
import { AnsweringContext } from "./RequestCard";
import { StillRunning } from "./StillRunning";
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

/**
 * How many requests wait, with the way to the oldest one. Announced apart from what the tool is doing: the
 * region is there before the first request, or its coming would not be read out.
 */
function RequestLine({ feed }: { feed: Feed }) {
  const waiting = useConversation(feed, (now) => now.requests) ?? [];
  const list = useList();
  const [first] = waiting;
  return (
    <div className={first !== undefined ? s.waiting : undefined}>
      <span role="status">{first !== undefined && `답을 기다리는 요청 ${waiting.length}개`}</span>
      {first !== undefined && (
        <Button size="sm" onClick={() => void list.jump(first, "box")}>
          요청 보기
        </Button>
      )}
    </div>
  );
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
  /** Texts put into the draft: each one takes the reader to the composer. */
  const [composed, setComposed] = useState(0);
  const compose = useCallback(
    (text: string) => {
      const drafts = useDrafts.getState();
      drafts.set(task.id, appendLast(drafts.text[task.id] ?? "", text));
      setComposed((count) => count + 1);
    },
    [task.id],
  );
  const answering = useMemo(
    () => (closed ? undefined : { task: task.id, feed, compose }),
    [closed, task.id, feed, compose],
  );
  return (
    <div className={s.chat} data-chat={task.id}>
      <ListProvider>
        <PermissionLine feed={feed} />
        <OpenedContext.Provider value={openedOf(task.id)}>
          <AnsweringContext.Provider value={answering}>
            <ChatList key={task.id} feed={feed} task={task} popout={popout} />
          </AnsweringContext.Provider>
          {!closed && <StillRunning feed={feed} tool={toolLabel(profiles, task.profile)} />}
        </OpenedContext.Provider>
        <ProcessLine task={task} feed={feed} popout={popout} />
        {/* A closed task answers anything with `bad_state`. */}
        {!closed && (
          <>
            <QueueList task={task} feed={feed} />
            <RequestLine feed={feed} />
            <Composer
              task={task}
              feed={feed}
              focusRequest={focusRequest === undefined && !composed ? undefined : (focusRequest ?? 0) + composed}
            />
          </>
        )}
      </ListProvider>
    </div>
  );
}
