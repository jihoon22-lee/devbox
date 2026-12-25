import { useDrafts } from "./drafts";

const MAX_BYTES = 64 * 1024;

/**
 * Adds `text` to the end of the task's draft, one blank line after what is there. Nothing is sent.
 * The drafts alone do not know whether the task is still open: the caller says "closed" before it calls.
 */
export function addQuote(agentId: string, text: string): "added" | "closed" | "tooLong" {
  const drafts = useDrafts.getState();
  const before = drafts.text[agentId] ?? "";
  const gap = !before || before.endsWith("\n\n") ? "" : before.endsWith("\n") ? "\n" : "\n\n";
  const next = `${before}${gap}${text}`;
  if (new TextEncoder().encode(next).length > MAX_BYTES) return "tooLong";
  drafts.set(agentId, next, true);
  return "added";
}
