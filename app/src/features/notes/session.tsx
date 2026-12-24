import { useEffect } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import type { OfflineJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { listenRewrites } from "./rewrite";

/**
 * Binds this window's document store to the daemon session and answers `notes.rewrite_request`
 * for the notes it holds. Mounted once per window (main and popouts) through `NotesCommands`.
 */
export function NotesSession({ journal, windowId }: { journal?: OfflineJournal; windowId?: string }) {
  const { client } = useRpcSession();
  useEffect(() => {
    const disconnect = useDocuments.getState().connect(client, {
      ...(journal ? { journal } : {}),
      ...(windowId ? { windowId } : {}),
    });
    const stopRewrites = listenRewrites(client);
    return () => {
      stopRewrites();
      disconnect();
    };
  }, [client, journal, windowId]);
  return null;
}
