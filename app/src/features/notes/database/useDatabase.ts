import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { DatabaseView, Row, RowGroup, View, ViewParams } from "../../../rpc/gen/rpc";
import { useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";

import { readStamp } from "./rowChanges";

export interface LoadedGroup {
  readAt?: number[];
  option: string | null;
  count: number;
  rows: Row[];
  more: boolean;
}
export interface Loaded {
  answer: DatabaseView;
  groups: LoadedGroup[];
}
export const rowKey = (row: Row): string => (row.id && row.problem?.kind !== "same_id" ? row.id : row.path);

interface Pages extends LoadedGroup {
  readAt: number[];
  cursor: string | null;
  pages: number;
}
interface Snapshot extends Loaded {
  groups: Pages[];
}
// A redirect carries no rows. It can never be mistaken for a page of the requested view.
type Reply = Snapshot | { fallback: View };
function matches(data: Reply, view: string | undefined): data is Snapshot {
  return "answer" in data && (view === undefined || data.answer.view === null || data.answer.view === view);
}
const method = "notes.database_view";
function first({ option, count, rows, nextCursor }: RowGroup, at: number): Pages {
  return { option, count, rows, readAt: rows.map(() => at), cursor: nextCursor, more: !!nextCursor, pages: 1 };
}

async function read(
  client: RpcClient,
  params: ViewParams,
  signal: AbortSignal,
  old?: Snapshot,
  extra?: string | null,
): Promise<Reply> {
  const ask = (cursor: string | null) => client.call(method, { ...params, cursor }, { signal });
  const depth = new Map(old?.groups.map((g) => [g.option, g.pages + (g.option === extra ? 1 : 0)]));
  for (let attempt = 1; ; attempt++) {
    try {
      // A next-page request can start with the cached prefix. A refresh builds a new snapshot off screen.
      const previous = attempt === 1 && extra !== undefined ? old : undefined;
      const at = readStamp();
      const answer = previous?.answer ?? (await ask(null));
      if (params.view !== null && answer.view !== null && params.view !== answer.view) {
        const fallback = answer.definition?.views.find((item) => item.id === answer.view);
        if (!fallback) throw new RpcError("internal");
        return { fallback };
      }
      const groups = previous?.groups.slice() ?? answer.groups.map((g) => first(g, at));
      for (const [index, group] of groups.entries()) {
        const wanted = old?.answer.view === answer.view ? (depth.get(group.option) ?? 1) : 1;
        if (!group.cursor || group.pages >= wanted) continue;
        const next = { ...group, rows: group.rows.slice(), readAt: group.readAt.slice() };
        while (next.cursor && next.pages < wanted) {
          const stamp = readStamp();
          const page = await ask(next.cursor);
          if (page.problem) return { answer: page, groups: [] };
          const part = page.groups[0];
          if (!part || part.option !== next.option || page.view !== answer.view || page.rev !== answer.rev)
            throw new RpcError("notes.stale_cursor");
          next.rows.push(...part.rows);
          next.readAt.push(...part.rows.map(() => stamp));
          next.pages++;
          next.cursor = part.nextCursor;
          next.more = !!next.cursor;
        }
        groups[index] = next;
      }
      return { answer, groups };
    } catch (error) {
      if (signal.aborted || attempt >= 3 || !(error instanceof RpcError) || error.code !== "notes.stale_cursor")
        throw error;
    }
  }
}

export function useDatabase(
  path: string,
  view: string | undefined,
  onFallback?: (view: View) => void,
): {
  loaded?: Loaded;
  error: RpcError | null;
  loading: boolean;
  hold(on: boolean): void;
  more(option: string | null): void;
  reload(): Promise<Loaded | null>;
} {
  const { client, state, qc, generation } = useRpcSession();
  const key = useMemo(
    () => [method, { at: { by: "path", path }, view: view ?? null, cursor: null }] as const,
    [path, view],
  );
  const extra = useRef<string | null | undefined>(undefined);
  const ready = state === "ready";
  const query = useQuery<Reply, RpcError>({
    queryKey: key,
    enabled: ready,
    networkMode: "always",
    retry: false,
    meta: { generation },
    queryFn: ({ signal }) => {
      const option = extra.current;
      extra.current = undefined;
      const cached = qc.getQueryData<Reply>(key);
      return read(client, key[1], signal, cached && matches(cached, view) ? cached : undefined, option);
    },
  });
  const { data, isFetching, isSuccess, isFetchedAfterMount, refetch } = query;
  const latest = data && matches(data, view) ? data : undefined;
  const [snapshot, freeze] = useState<{ key: typeof key; loaded: Loaded }>();
  const held = snapshot?.key === key ? snapshot.loaded : undefined;
  const loaded = held ?? latest;
  useLayoutEffect(() => {
    if (!ready || !isSuccess || isFetching || !data || loaded) return;
    const current = qc.getQueryState(key);
    if (current?.data !== data || current.fetchStatus !== "idle" || current.isInvalidated) return;
    if (!isFetchedAfterMount || !("fallback" in data)) {
      // Another observer may have left a redirect just before this selection.
      void refetch({ cancelRefetch: false });
      return;
    }
    qc.removeQueries({ queryKey: key, exact: true });
    onFallback?.(data.fallback);
  }, [ready, isSuccess, isFetching, data, loaded, qc, key, isFetchedAfterMount, refetch, onFallback]);
  useTopicInvalidation("notes.changed", [[method], ["notes.row"]], (event) => event.databases);
  // A fence may have only just been saved, before the index knows this is a database.
  useTopicInvalidation("notes.changed", [key], (event) => {
    const error = qc.getQueryState(key)?.error;
    return !event.databases && error instanceof RpcError && error.code === "notes.not_found";
  });
  return {
    loaded,
    error: held ? null : query.error,
    hold(on) {
      freeze(on && loaded ? { key, loaded } : undefined);
    },
    loading: query.isFetching,
    more(option) {
      if (
        held ||
        !ready ||
        qc.isFetching({ queryKey: key }) ||
        !loaded?.groups.some((g) => g.option === option && g.more)
      )
        return;
      extra.current = option;
      void query.refetch({ cancelRefetch: false });
    },
    async reload() {
      if (!ready) return null;
      const answer = await query.refetch();
      return answer.isSuccess && matches(answer.data, view) ? answer.data : null;
    },
  };
}
