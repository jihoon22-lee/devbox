import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import type { WorkspaceStatus } from "../../rpc/gen/rpc";
import { pacer } from "../../rpc/paced";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { shareRuntimeList } from "../../rpc/revisions";

export const statusKey = (id: string) => ["workspaces.status", { id }];

export function useWorkspace(id: string) {
  const { client, qc, state } = useRpcSession();
  const online = state === "ready";
  const list = useRpcQuery("workspaces.list", {}, { refetchOnMount: "always", refetchOnWindowFocus: "always" });
  const key = statusKey(id);
  // Project trust, tools and linked tasks can change even when the workspace revision stays equal.
  const detail = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => client.call("workspaces.status", { id }, { signal }),
    enabled: online && !!id,
    structuralSharing: shareRuntimeList,
    refetchOnWindowFocus: "always",
    refetchOnMount: "always",
    networkMode: "always",
    retry: false,
  });
  // Share the subscription across the list and the active detail, including when selection changes.
  useTopicInvalidation("workspaces.changed", [["workspaces.list", {}], ["workspaces.status"]]);
  useEffect(() => {
    if (!id) return;
    const key = statusKey(id);
    const filters = { queryKey: key, type: "active" as const };
    const refresh = pacer(async () => {
      if (client.state !== "ready") return;
      const joined = qc.isFetching(filters) > 0;
      void qc.invalidateQueries({ queryKey: key, refetchType: "none" });
      await qc.refetchQueries(filters, { cancelRefetch: false });
      // A read started before this change can return its old snapshot. Join it, then read just once more.
      if (joined) refresh.now();
    });
    let queued = false;
    const sync = () => {
      if (queued) return;
      queued = true;
      queueMicrotask(() => {
        queued = false;
        refresh.now();
      });
    };
    // Revisions of the task and project stores are not comparable to workspace revisions.
    const projects = client.subscribe("projects.changed", refresh.changed, sync, { resyncOnSubscribe: true });
    const tasks = client.subscribe(
      "agents.changed",
      (_, event) => {
        const value = qc.getQueryData<WorkspaceStatus>(key);
        if (
          !value ||
          qc.isFetching(filters) > 0 ||
          value.members.some((m) => m.task === event.id || m.issue === "unconfirmed")
        )
          refresh.changed();
      },
      sync,
      { resyncOnSubscribe: true },
    );
    return () => {
      refresh.stop();
      tasks();
      projects();
    };
  }, [client, id, qc]);
  const value = detail.data?.workspace.id === id ? detail.data : undefined;
  const header = list.data?.items.find((h) => h.id === id);
  const stale =
    !!id &&
    !!value &&
    !!list.data &&
    !list.isFetching &&
    (header ? header.version > value.workspace.version : BigInt(list.data.rev) >= BigInt(value.rev));
  const ready = online && !!value && !detail.isError && !detail.isFetching && !stale;
  return { list, detail, value, header, stale, ready, online };
}
