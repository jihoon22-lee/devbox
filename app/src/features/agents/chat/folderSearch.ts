/** The file search in the work folder of one task, through a view of it that is opened once. */
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { FolderHit, FolderView } from "../../../rpc/gen/rpc";

export interface FolderSearch {
  /** `undefined`: something else was asked in the meantime. */
  find(query: string): Promise<{ items: FolderHit[]; truncated: boolean } | undefined>;
}

/** The daemon was started anew or dropped the view unused, or the folder is another one now. */
const lost = (error: unknown) =>
  error instanceof RpcError && (error.code === "folders.not_found" || error.code === "folders.gone");

export function folderSearch(client: RpcClient, task: string): FolderSearch {
  let view: Promise<FolderView> | undefined;
  let asked = 0;
  const opened = () => {
    if (view) return view;
    const opening = client.call("folders.open", { task });
    view = opening;
    // A refusal is not kept: the next search tries again.
    opening.catch(() => {
      if (view === opening) view = undefined;
    });
    return opening;
  };
  return {
    async find(query) {
      const mine = ++asked;
      for (let again = false; ; again = true) {
        const used = opened();
        try {
          const { id } = await used;
          if (mine !== asked) return undefined;
          const hits = await client.call("folders.find", { view: id, query, limit: 50 });
          return mine === asked ? hits : undefined;
        } catch (error) {
          if (lost(error) && view === used) view = undefined;
          if (mine !== asked) return undefined;
          if (again || !lost(error)) throw error;
        }
      }
    },
  };
}

const windows = new WeakMap<RpcClient, Map<string, FolderSearch>>();
/** The one search of a task, so that its folder is not opened again each time the conversation is shown. */
export function searchOf(client: RpcClient, task: string): FolderSearch {
  let tasks = windows.get(client);
  if (!tasks) {
    tasks = new Map();
    windows.set(client, tasks);
  }
  let search = tasks.get(task);
  if (!search) {
    search = folderSearch(client, task);
    tasks.set(task, search);
  }
  return search;
}
