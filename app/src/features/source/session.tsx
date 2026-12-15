import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect, useLayoutEffect } from "react";
import { useRpc } from "../../rpc/RpcProvider";
import { SourceGitSession } from "./SourceGitSession";
import { bindSourceWorkspace, syncDocumentTabs, useSource } from "./store";

export function invalidateProjectTrees(query: QueryClient, projectIds: readonly string[]) {
  const ids = new Set(projectIds.filter(Boolean));
  if (!ids.size) return query.invalidateQueries({ queryKey: ["files.tree"] });
  return query.invalidateQueries({
    queryKey: ["files.tree"],
    predicate: (q) => ids.has((q.queryKey[1] as { projectId?: string } | undefined)?.projectId ?? ""),
  });
}
export const projectIdFromRoot = (root: string) => (root.startsWith("project:") ? root.slice(8) : "");

export function SourceSession({ restore = false }: { restore?: boolean }) {
  useLayoutEffect(() => {
    if (restore) return bindSourceWorkspace();
  }, [restore]);
  const client = useRpc();
  const query = useQueryClient();
  useEffect(() => syncDocumentTabs(), []);
  useEffect(
    () =>
      client.subscribe(
        "documents.moved",
        (_rev, moved) => {
          useSource.getState().send({ type: "rename", from: moved.from, to: moved.to });
          const ids = [projectIdFromRoot(moved.from.root), projectIdFromRoot(moved.to.root)].filter(Boolean);
          if (ids.length) void invalidateProjectTrees(query, ids);
        },
        () => {
          void query.invalidateQueries({ queryKey: ["files.tree"] });
        },
      ),
    [client, query],
  );
  return <SourceGitSession />;
}
