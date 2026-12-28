import { checkedDraft, putLast, useDrafts } from "../detail/drafts";
import { useParts, wasDeleted } from "./parts/parts";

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
