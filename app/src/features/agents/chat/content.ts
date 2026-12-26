import type { ChatContent } from "../../../rpc/gen/rpc";
import { behindName } from "../detail/drafts";

/** What a draft goes out as: a command only if it is marked and its text still starts with that name. */
export function contentOf({
  text,
  command,
  images,
}: {
  text: string;
  command?: string;
  images?: string[];
}): ChatContent {
  if (command !== undefined) {
    const args = behindName(text, command);
    if (args !== undefined) return { type: "command", name: command, args: args.trim() };
  }
  return { type: "text", text: text.trim(), ...(images?.length ? { images } : {}) };
}

/** Tells requests apart (`submission`): the same letters as a text and as a command are two requests. */
export const contentKey = (content: ChatContent): string =>
  content.type === "text" ? textKey(content.text, content.images) : `\0${content.name}\0${content.args}`;

export const textKey = (text: string, images?: string[]) =>
  images?.length ? `\0images:${JSON.stringify([text, images])}` : text;

/** As it is read on screen. */
export const contentText = (content: ChatContent): string =>
  content.type === "text" ? content.text : `/${content.name} ${content.args}`.trim();
