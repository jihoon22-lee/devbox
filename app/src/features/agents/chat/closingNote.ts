import { type AgentTask, isChat } from "../model";
import { isEdited, useQueueEdits } from "./queueEditing";
import { returns } from "./submission";

/**
 * What goes with the list of reserved instructions as the task is ended, a sentence for each: a closed conversation
 * shows no list. Empty if there is nothing. An edit is known in the window that holds it only.
 */
export function closingNote(task: AgentTask): string {
  if (!isChat(task)) return "";
  const { waiting = 0, unknown = false } = task.chat ?? {};
  const edit = useQueueEdits.getState().edits[task.id];
  return [
    waiting > 0 && ` 예약한 지시 ${waiting}개는 보내지 않습니다.`,
    (unknown || returns(task.id).length > 0) && " 전달을 확인하지 못한 지시는 목록에서 사라집니다.",
    edit && isEdited(edit) && " 고치던 예약의 글은 사라집니다.",
  ]
    .filter(Boolean)
    .join("");
}
