import { draftOf } from "../../detail/drafts";
import { INPUT_BYTES } from "../../limits";
import { bytesOf, canSend } from "../../quotes/quote";
import { checking, subscribeSubmissions } from "../submission";
import { partsOf, useParts, wasDeleted } from "./parts";
import { imageLimit, uploadsOf, useFiles } from "./upload";

/** A press can precede the storage event of another window. Never send a different selection silently. */
function currentParts(task: string) {
  const shown = partsOf(task);
  useParts.getState().change(task, (now) => now);
  return shown === partsOf(task) && !useParts.getState().conflicts[task];
}
export function written(task: string) {
  return canSend(draftOf(task).text, partsOf(task).quotes);
}
export function partsStatus(task: string) {
  if (useParts.getState().conflicts[task]) return "conflict";
  const { pending, images, quotes } = partsOf(task);
  const picks = uploadsOf(task);
  if (quotes.length && bytesOf(draftOf(task).text, quotes) > INPUT_BYTES) return "tooLong";
  if (imageLimit(images) || picks.some((row) => !row.outside && row.state === "failed")) return "failed";
  if (picks.some((p) => p.quoting)) return "masking";
  if (pending.length || images.some((i) => !i.size) || picks.some((p) => !p.outside)) return "loading";
  if (!images.length && !quotes.length) return "none";
  return checking(task) ? "checking" : "ready";
}
export function canPost(task: string, command: boolean, joining = false) {
  if (wasDeleted(task) || !currentParts(task)) return false;
  const parts = partsStatus(task);
  if (parts !== "none" && parts !== "ready") return false;
  return !(command && parts !== "none") && !(joining && partsOf(task).images.length);
}
export function subscribeParts(run: () => void) {
  const parts = useParts.subscribe(run);
  const files = useFiles.subscribe(run);
  const submits = subscribeSubmissions(run);
  return () => {
    parts();
    files();
    submits();
  };
}
