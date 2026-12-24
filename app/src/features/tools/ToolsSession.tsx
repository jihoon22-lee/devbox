/** The API backend of the main window: the tools list and the tools pane use the same one. */
import { type ReactNode, useEffect, useMemo } from "react";
import { useRpc } from "../../rpc/RpcProvider";
import { ApiBackendProvider } from "./api/backend";
import { rpcBackend } from "./api/rpcBackend";
import { bumpCollections } from "./api/useCollections";

export function ToolsSession({ children }: { children: ReactNode }) {
  const client = useRpc();
  const backend = useMemo(() => rpcBackend(client), [client]);
  useEffect(() => {
    const offCollections = client.subscribe("api.collections_changed", bumpCollections, bumpCollections);
    // These backend reads live outside the RPC query cache. Retry only reads
    // when Welcome/reconnect makes the client ready; never replay a send.
    const offState = client.onState((state) => {
      if (state === "ready") bumpCollections();
    });
    return () => {
      offState();
      offCollections();
    };
  }, [client]);
  return <ApiBackendProvider backend={backend}>{children}</ApiBackendProvider>;
}
