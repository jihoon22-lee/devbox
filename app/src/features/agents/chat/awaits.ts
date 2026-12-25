import type { ChatFile, TimelineItem } from "../../../rpc/gen/rpc";
import type { Feed } from "./feed";

const filesKey = (files: ChatFile[]) => JSON.stringify(files.map(({ path, change }) => [path, change]));

/** What a command or a change that is not done yet is about. */
function runs({ open, body }: TimelineItem): string | undefined {
  if (!open || (body.kind !== "command" && body.kind !== "files") || body.status !== "running") return undefined;
  return body.kind === "command" ? `command ${body.command}` : `files ${filesKey(body.files)}`;
}
/** What an approval that was not given yet is about, in the same words. */
function asked({ open, body }: TimelineItem): string | undefined {
  if (!open || body.kind !== "request" || body.ask.type !== "permission") return undefined;
  const { action, subject, files } = body.ask;
  if (action === "command") return `command ${subject}`;
  return action === "files" ? `files ${filesKey(files)}` : undefined;
}

/**
 * Whether the command or the change at `position` waits for the user. A request names its item by a key that the
 * rows do not have, so they are compared by what they show. Of several that show the same, all have to be asked for:
 * otherwise nobody can tell which one it is.
 */
export function awaitsApproval(feed: Feed, position: number): boolean {
  const own = feed.row(position);
  const about = own && runs(own);
  if (about === undefined) return false;
  let requests = 0;
  let alike = 0;
  for (const at of feed.open()) {
    const item = feed.row(at);
    if (!item || item.turn !== own?.turn) continue;
    if (asked(item) === about) requests++;
    if (runs(item) === about) alike++;
  }
  return requests > 0 && requests >= alike;
}
