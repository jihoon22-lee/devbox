import { draftOf, storedEdits } from "../detail/drafts";
import { isEdited, useQueueEdits } from "./queueEditing";
import { forgetNumbers, returns } from "./submission";

/**
 * Drops what is kept of a task that was ended: nothing is sent in it again. All of it stays while a text is there that
 * may not have gone, for that text is nowhere else.
 */
export function forgetEnded(task: string): void {
  const { edits, set } = useQueueEdits.getState();
  // Another window may have gone on with the same edit. This one is not told.
  const edited = [edits[task], storedEdits()[task]].some((edit) => edit && isEdited(edit));
  if (draftOf(task).text || returns(task).length > 0 || edited) return;
  if (edits[task]) set(task);
  forgetNumbers(task);
}
