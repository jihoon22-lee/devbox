import { draftOf, latestDraft, otherEdits, storedEdits } from "../detail/drafts";
import { writing } from "../detail/writing";
import { dropReadings } from "./opened";
import { isEdited, useQueueEdits } from "./queueEditing";
import { forgetNumbers, returns } from "./submission";

/**
 * Drops what is kept of a task that was ended: nothing is sent in it again. All of it stays while a text is there that
 * may not have gone, for that text is nowhere else.
 */
export function forgetEnded(task: string): void {
  dropReadings(task);
  void writing(() => {
    const { edits, set } = useQueueEdits.getState();
    // An edit that was begun in another window is only in the storage.
    const edited = [edits[task], storedEdits()[task], ...(otherEdits()[task] ?? [])].some(
      (edit) => edit && isEdited(edit),
    );
    if (draftOf(task).text || latestDraft(task) || returns(task).length > 0 || edited) return;
    if (edits[task]) set(task);
    forgetNumbers(task);
  });
}
