import { useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import type { Methods } from "../../rpc/gen/rpc";
import { type MutationIntent, useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import type { Scope } from "../projects/store";

export type Session = Methods["terminal.create"]["result"];
export type NewSession = Methods["terminal.create"]["params"];
const POLL_MS = 2000;
interface Options {
  enabled?: boolean;
  poll?: boolean;
  /** A pane may reuse one recent observation of its own live session. */
  shownId?: string;
}
/** Always every shell: whether one is alive must not depend on what a list shows. */
function useSessionQuery({ enabled, poll = true, shownId }: Options) {
  const params = { projectId: null };
  const query = useRpcQuery("terminal.list", params, {
    enabled,
    staleTime: shownId
      ? ({ state }) =>
          state.status === "success" && state.data?.items.some((item) => item.id === shownId && item.alive)
            ? POLL_MS
            : 0
      : 0,
    // Without the poll the list is read again on `terminal.changed` and when the window gets the focus.
    refetchInterval: poll ? POLL_MS : false,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: shownId ? "always" : true,
  });
  useTopicInvalidation("terminal.changed", [["terminal.list", params]]);
  return query;
}
/** A background read changing fetch status alone leaves the tab labels untouched. */
export function useSessionItems(enabled: boolean) {
  return useSessionQuery({ enabled, poll: false }).data?.items ?? [];
}
export function useSessions(options: Options = {}) {
  const query = useSessionQuery(options);
  const items = useMemo(() => query.data?.items ?? [], [query.data]);
  return { ...query, items };
}
/** Which shells a list shows. Never use the result to decide that a shell is gone. */
export function inScope(items: Session[], scope: Scope): Session[] {
  if (scope.kind === "all") return items;
  return items.filter((session) => (scope.kind === "project" ? session.projectId === scope.id : !session.projectId));
}
export function useCreateSession(retained?: { current: MutationIntent | null }) {
  const mutation = useRpcMutation("terminal.create", retained);
  const cache = useQueryClient();
  return async (params: NewSession) => {
    const session = await mutation.mutateAsync(params);
    // A terminal.changed refetch may start before create's reply. Cancel that older
    // snapshot before refreshing the list so pruning cannot erase the new pane.
    await cache.cancelQueries({ queryKey: ["terminal.list"] });
    // Query snapshots carry daemon revisions. A synthetic update at the old
    // revision is intentionally rejected by shareByRevision; wait for the real
    // post-create snapshot before releasing the caller's pruning guard.
    await cache.invalidateQueries({ queryKey: ["terminal.list"], refetchType: "all" });
    return session;
  };
}
