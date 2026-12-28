import { checkedDrafts } from "../detail/draftStorage";
import { draftOf } from "../detail/drafts";
import { writing } from "../detail/writing";
import { dropReadings } from "./opened";
import { isEdited, useQueueEdits } from "./queueEditing";
import { forgetNumbers } from "./submission";
import { checkedBook } from "./submitBook";

/**
 * Drops what is kept of a task that was ended: nothing is sent in it again. All of it stays while a text is there that
 * may not have gone, for that text is nowhere else.
 */
export function forgetEnded(task: string): void {
  dropReadings(task);
  void writing(() => {
    const { edits, set } = useQueueEdits.getState();
    const saved = checkedDrafts();
    if (!saved || saved.text[task] || draftOf(task).text) return;
    // An edit that was begun in another window is only in the storage.
    const edited = [edits[task], saved.edits?.[task], ...(saved.alternatives?.[task] ?? [])].some(
      (edit) => edit && isEdited(edit),
    );
    if (edited) return;
    const book = checkedBook();
    if (!book || book.back.some((row) => row.task === task) || book.sent.some((row) => row.task === task && row.copy))
      return;
    if (edits[task]) set(task);
    forgetNumbers(task, book);
  });
}
