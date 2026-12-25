import { draftOf } from "../detail/drafts";
import { isEdited, useQueueEdits } from "./queueEditing";
import { forgetNumbers, returns } from "./submission";

/**
 * Drops what is kept of a task that was ended: nothing is sent in it again. All of it stays while a text is there that
 * may not have gone, for that text is nowhere else.
 */
export function forgetEnded(task: string): void {
  const { edits, set } = useQueueEdits.getState();
  const edit = edits[task];
  if (draftOf(task).text || returns(task).length > 0 || (edit && isEdited(edit))) return;
  if (edit) set(task);
  forgetNumbers(task);
}
