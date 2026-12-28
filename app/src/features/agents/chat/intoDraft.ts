import { checkedDrafts, markOf } from "../detail/draftStorage";
import { checkedDraft, composingDrafts, endsIn, putLast, useDrafts } from "../detail/drafts";
import { persistedImages, useParts, wasDeleted } from "./parts/parts";
import { type Back, type Recovery, read, receiptCopy, type Sent } from "./submitBook";

export const covered = (draft: string, text: string) =>
  (draft.startsWith(text) && /^(\s|$)/.test(draft.slice(text.length))) || endsIn(draft, text);

/** The words in the editor may only exist in memory. A negative reply can
 * retire its copy only when storage also has the selected command and images. */
export function savedCopy(task: string, { text, command, images }: Back) {
  const saved = checkedDrafts();
  if (!saved || composingDrafts.has(task) || saved.inputs?.[task] !== undefined) return false;
  const raw = saved.text[task] ?? "";
  const draft = raw.trim();
  if (!covered(draft, text)) return false;
  if ((command || draft.startsWith(text)) && markOf(raw, saved.marks[task]).name !== command) return false;
  return !images?.length || persistedImages(task, images);
}

/**
 * The one way a text comes back into the draft: from the queue, or because it did not go. Only an empty draft can take
 * it as a command.
 */
export function intoDraft(
  task: string,
  text: string,
  command?: string,
  images?: string[],
  saved = checkedDrafts(),
): boolean {
  const current = saved && checkedDraft(task, saved);
  // A failed read does not mean the editor's older text is still current.
  // Keep the recovery row (including its images) available for a later try.
  if (current === undefined || wasDeleted(task)) return false;
  // A queue row holds only IDs. The composer reads the metadata before sending is allowed.
  if (images?.length)
    useParts.getState().change(task, (now) => ({
      ...now,
      images: [
        ...now.images,
        ...images
          .filter((id) => !now.images.some((i) => i.id === id))
          .map((id) => ({ id, name: "그림", size: 0, mime: "" })),
      ],
    }));
  const drafts = useDrafts.getState();
  if (current.trim()) putLast(task, text, saved);
  else drafts.write(task, text, command === undefined ? { origin: "outside" } : { name: command, origin: "typed" });
  return true;
}

/** The texts of this task that are still on their way. */
export function returns(task: string, { back, sent, stops } = read()): Recovery[] {
  const rows = back.filter((entry) => entry.task === task);
  const copies: Pick<Sent, "requestId" | "copy" | "outcome" | "unresolved">[] = sent.filter(
    (entry) => entry.task === task && entry.copy,
  );
  // A stop has no outstanding submission. Matching words in the editor
  // cannot stand in for the saved images when the window is reopened.
  for (const stop of stops ?? [])
    if (stop.task === task && stop.copy) copies.push({ requestId: stop.key, copy: stop.copy, unresolved: 0 });
  if (copies.length) {
    const now = checkedDraft(task)?.trim();
    for (const entry of copies) {
      const { requestId, unresolved } = entry;
      const copy = receiptCopy(entry);
      if (!copy || rows.some((row) => row.instruction === requestId)) continue;
      if (now !== undefined && covered(now, copy.text) && (unresolved !== 0 || savedCopy(task, copy))) continue;
      rows.push({ ...copy, task, instruction: requestId });
    }
  }
  return rows.map(({ task: _, stopHash: _hash, ...row }) => row);
}
