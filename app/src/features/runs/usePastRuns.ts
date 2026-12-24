import { useState } from "react";
import { RpcError } from "../../rpc/client";
import type { Run, RunOwner, RunsCursor, RunsResult } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { usePageVisible } from "../../shell/visibility";
import { ownerKey } from "./overview";

const PAGE = 100;

interface Held {
  key: string;
  /** The first page already merged into `runs`. */
  first?: RunsResult;
  runs: Run[];
  cursor?: RunsCursor;
}

/**
 * A reread first page takes the front of the held rows. The rest stays behind it only if the two
 * meet: without a shared row, runs may be missing in between, so the held rows are dropped.
 */
function merge(held: Held, first: RunsResult): Held {
  const meets = first.items.some((item) =>
    held.runs.some((run) => run.id === item.id && run.startedMs === item.startedMs),
  );
  const ids = new Set(first.items.map((item) => item.id));
  const behind = meets ? held.runs.filter((run) => !ids.has(run.id)) : [];
  // The same next page keeps its object, so that an answer on its way still counts.
  const same = JSON.stringify(first.nextCursor) === JSON.stringify(held.cursor);
  return {
    key: held.key,
    first,
    runs: [...first.items, ...behind],
    cursor: behind.length || same ? held.cursor : first.nextCursor,
  };
}

/** The runs of one definition, 100 at a time, in the daemon's order. */
export function usePastRuns(
  owner: RunOwner,
  defId: string,
): {
  runs: Run[];
  older: Set<string>;
  more: boolean;
  loadMore(): void;
  loading: boolean;
  error: RpcError | null;
  retry(): void;
} {
  const client = useRpc();
  const whose = owner.kind === "project" ? { projectId: owner.id } : { owner, projectId: null };
  const params = { ...whose, defId, limit: PAGE, cursor: { at: "newest" } as const };
  const visible = usePageVisible();
  const first = useRpcQuery("runtime.runs", params, { enabled: visible });
  useTopicInvalidation("runtime.changed", [["runtime.runs", params]]);

  const key = JSON.stringify([ownerKey(owner), defId]);
  const [state, setState] = useState<Held>({ key, runs: [] });
  let held = state.key === key ? state : { key, runs: [] };
  if (first.data && held.first !== first.data) held = merge(held, first.data);
  if (held !== state) setState(held);

  const [next, setNext] = useState<{ cursor: RunsCursor; error?: RpcError }>();
  // An answer or a failure of another cursor's page says nothing about the rows held now.
  const pending = next?.cursor === held.cursor ? next : undefined;
  const loading = !!pending && !pending.error;
  const loadMore = () => {
    const cursor = held.cursor;
    if (!cursor || loading) return;
    const request = { cursor };
    setNext(request);
    client.call("runtime.runs", { ...params, cursor }).then(
      (page) => {
        setState((old) => {
          if (old.cursor !== cursor) return old;
          const ids = new Set(old.runs.map((run) => run.id));
          return {
            ...old,
            runs: [...old.runs, ...page.items.filter((run) => !ids.has(run.id))],
            cursor: page.nextCursor,
          };
        });
        setNext((now) => (now === request ? undefined : now));
      },
      (error: unknown) => {
        const failed = error instanceof RpcError ? error : new RpcError("internal");
        setNext((now) => (now === request ? { cursor, error: failed } : now));
      },
    );
  };
  return {
    runs: held.runs,
    older: new Set(held.runs.slice(held.first?.items.length ?? 0).map((item) => item.id)),
    more: !!held.cursor,
    loadMore,
    loading: first.isFetching || loading,
    error: first.error ?? pending?.error ?? null,
    retry: () => {
      if (first.error) void first.refetch();
      else loadMore();
    },
  };
}
