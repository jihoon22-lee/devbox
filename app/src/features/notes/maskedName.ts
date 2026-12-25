import type { RpcClient } from "../../rpc/client";
import type { InsertPlace } from "../../rpc/gen/rpc";
import { oneLine } from "./subPage";

/** A place every vault has, for a preview of which only the text counts. */
const ANYWHERE: InsertPlace = { kind: "new", folder: "", title: "노트", template: null };

/**
 * The name of a task, a run or a file as it may stand in a note: one line in which the daemon masked the
 * stored values. It masks only the texts it is given, never a title or what an editor writes.
 */
export async function maskedName(client: RpcClient, name: string): Promise<string> {
  const mask = async (text: string) =>
    (await client.call("notes.insert_preview", { place: ANYWHERE, text, sources: [] })).text;
  const masked = await mask(name.replace(/\p{Cc}/gu, " "));
  // A value with single blanks may appear only on the line it becomes.
  const line = oneLine(masked);
  return line === masked ? line : mask(line);
}
