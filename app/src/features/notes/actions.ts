import { type RpcClient, RpcError } from "../../rpc/client";
import { messageFor } from "../../rpc/messages";
import { useToasts } from "../../ui";
import { startedHere } from "../../workbench/input";
import { openTarget } from "../../workbench/open";
import { noteMemory } from "./noteMemory";
import { noteTarget } from "./notePaths";
import { newNoteFolder } from "./useNoteList";

export function showError(error: unknown) {
  const e = error instanceof RpcError ? error : new RpcError("internal");
  const message = messageFor(e.code, e.detail);
  useToasts
    .getState()
    .push({ tone: "danger", title: message.title, ...(message.action ? { body: message.action } : {}) });
}

export function setFavorite(vault: string, path: string, on: boolean): void {
  if (!noteMemory.favorite(vault, path, on))
    useToasts.getState().push({ tone: "warn", title: "즐겨찾기는 200개까지입니다." });
}

/** Opens a note the user asked to be made or found: behind when they went elsewhere while waiting. */
function show(path: string, stayed: () => boolean): boolean {
  const here = stayed();
  openTarget(noteTarget(path), here ? {} : { show: "behind" });
  return here;
}

/** `notes.create` with the default body; the daemon picks a free name (`새 노트 2`, …). */
export async function createNote(client: RpcClient, folder = newNoteFolder()): Promise<string | undefined> {
  const stayed = startedHere();
  try {
    const { path } = await client.call("notes.create", { folder, title: "새 노트", template: null });
    return show(path, stayed) ? path : undefined;
  } catch (error) {
    showError(error);
    return undefined;
  }
}

/** Today's daily note (`notes.daily`, created from the daily template when missing). */
export async function openDaily(client: RpcClient): Promise<string | undefined> {
  const stayed = startedHere();
  try {
    const { path } = await client.call("notes.daily", { date: null });
    return show(path, stayed) ? path : undefined;
  } catch (error) {
    showError(error);
    return undefined;
  }
}
