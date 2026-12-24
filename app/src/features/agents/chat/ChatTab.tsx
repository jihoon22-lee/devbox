import { type ReactNode, useCallback, useMemo, useState } from "react";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import { appendLast, useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import { ChatItems, useListedChat } from "./ChatItems";
import { Composer } from "./Composer";
import { ProcessLine } from "./ProcessLine";
import { QueueList } from "./QueueList";

/** The permission the tool says it works with. */
function permissionLine(conversation: ChatConversation | undefined) {
  const reported = conversation?.reported.permission;
  if (!reported) return undefined;
  const name = conversation.permissions.find((choice) => choice.value === reported.value)?.label;
  return name ? `권한: ${name} · ${reported.detail}` : `권한: ${reported.detail}`;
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
  const chat = useListedChat(task.id);
  const { view } = chat;
  const permission = permissionLine(view.conversation);
  const closed = task.state === "closed";
  const waiting = view.conversation?.requests ?? [];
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
  const { conversation, reread } = view;
  const answering = useMemo(
    () => (closed ? undefined : { task: task.id, conversation, reread, compose }),
    [closed, task.id, conversation, reread, compose],
  );
  return (
    <div className={s.chat}>
      {permission && <p className={s.permission}>{permission}</p>}
      <ChatItems chat={chat} workdir={task.workdir} answering={answering} />
      <ProcessLine
        task={task}
        conversation={view.conversation}
        preparing={view.items.some((item) => item.open && item.body.kind === "preparation")}
        popout={popout}
      />
      {/* A closed task answers anything with `bad_state`. */}
      {!closed && (
        <>
          {view.conversation && <QueueList task={task} conversation={view.conversation} gone={view.gone} />}
          {/* Announced apart from what the tool is doing. The region is there before the first request, or
              its coming would not be read out. */}
          <div className={waiting.length > 0 ? s.waiting : undefined}>
            <span role="status">{waiting.length > 0 && `답을 기다리는 요청 ${waiting.length}개`}</span>
            {waiting.length > 0 && (
              <Button size="sm" onClick={() => void chat.show(waiting[0]!)}>
                요청 보기
              </Button>
            )}
          </div>
          <Composer
            task={task}
            conversation={view.conversation}
            items={view.items}
            focusRequest={focusRequest === undefined && !composed ? undefined : (focusRequest ?? 0) + composed}
          />
        </>
      )}
    </div>
  );
}
