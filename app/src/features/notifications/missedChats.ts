import { type AgentTask, isChat } from "../agents/model";
import type { NoticeInput } from "./store";

/** Of the notices first seen on a connection that came back, those of conversations. */
export function missedChats(reconnected: boolean, added: NoticeInput[], tasks: AgentTask[]): NoticeInput[] {
  if (!reconnected) return [];
  const chats = new Set(tasks.filter(isChat).map((task) => task.id));
  return added.filter((notice) => !!notice.id && chats.has(notice.id));
}
