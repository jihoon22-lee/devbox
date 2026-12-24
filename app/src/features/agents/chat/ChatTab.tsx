import type { ReactNode } from "react";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import { ChatItems, useListedChat } from "./ChatItems";
import { ProcessLine } from "./ProcessLine";

/** The permission the tool says it works with. */
function permissionLine(conversation: ChatConversation | undefined) {
  const reported = conversation?.reported.permission;
  if (!reported) return undefined;
  const name = conversation.permissions.find((choice) => choice.value === reported.value)?.label;
  return name ? `권한: ${name} · ${reported.detail}` : `권한: ${reported.detail}`;
}

export function ChatTab({ task }: { task: AgentTask }): ReactNode {
  const chat = useListedChat(task.id);
  const { view } = chat;
  const permission = permissionLine(view.conversation);
  return (
    <div className={s.chat}>
      {permission && <p className={s.permission}>{permission}</p>}
      <ChatItems chat={chat} workdir={task.workdir} />
      <ProcessLine
        task={task}
        conversation={view.conversation}
        preparing={view.items.some((item) => item.open && item.body.kind === "preparation")}
      />
    </div>
  );
}
