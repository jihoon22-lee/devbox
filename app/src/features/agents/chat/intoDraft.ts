import { checkedDrafts, markOf } from "../detail/draftStorage";
import { checkedDraft, composingDrafts, endsIn, putLast, useDrafts } from "../detail/drafts";
import { persistedImages, useParts, wasDeleted } from "./parts/parts";
import type { Back } from "./submitBook";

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
  current = checkedDraft(task),
): boolean {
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
  if (current.trim()) putLast(task, text, current);
  else drafts.write(task, text, command === undefined ? { origin: "outside" } : { name: command, origin: "typed" });
  return true;
}
