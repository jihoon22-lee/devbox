import { useQuery } from "@tanstack/react-query";
import { useRef } from "react";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { DatabaseView, Row, RowGroup, ViewParams } from "../../../rpc/gen/rpc";
import { useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";

export interface LoadedGroup {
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
  cursor: string | null;
  pages: number;
}
interface Snapshot extends Loaded {
  groups: Pages[];
}
const method = "notes.database_view";
function first({ option, count, rows, nextCursor }: RowGroup): Pages {
  return { option, count, rows, cursor: nextCursor, more: !!nextCursor, pages: 1 };
}

async function read(
  client: RpcClient,
  params: ViewParams,
  signal: AbortSignal,
  old?: Snapshot,
  extra?: string | null,
): Promise<Snapshot> {
  const ask = (cursor: string | null) => client.call(method, { ...params, cursor }, { signal });
  const depth = new Map(old?.groups.map((g) => [g.option, g.pages + (g.option === extra ? 1 : 0)]));
  for (let attempt = 1; ; attempt++) {
    try {
      // A next-page request can start with the cached prefix. A refresh builds a new snapshot off screen.
      const previous = attempt === 1 && extra !== undefined ? old : undefined;
      const answer = previous?.answer ?? (await ask(null));
      const groups = previous?.groups.slice() ?? answer.groups.map(first);
      for (const [index, group] of groups.entries()) {
        const wanted = old?.answer.view === answer.view ? (depth.get(group.option) ?? 1) : 1;
        if (!group.cursor || group.pages >= wanted) continue;
        const next = { ...group, rows: group.rows.slice() };
        while (next.cursor && next.pages < wanted) {
          const page = await ask(next.cursor);
          const part = page.groups[0];
          if (!part || part.option !== next.option || page.view !== answer.view || page.rev !== answer.rev)
            throw new RpcError("notes.stale_cursor");
          next.rows.push(...part.rows);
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
): {
  loaded?: Loaded;
  error: RpcError | null;
  loading: boolean;
  more(option: string | null): void;
  reload(): Promise<Loaded | null>;
} {
  const { client, state, qc, generation } = useRpcSession();
  const params: ViewParams = { at: { by: "path", path }, view: view ?? null, cursor: null };
  const key = [method, params];
  const extra = useRef<string | null | undefined>(undefined);
  const ready = state === "ready";
  const query = useQuery<Snapshot, RpcError>({
    queryKey: key,
    enabled: ready,
    networkMode: "always",
    retry: false,
    meta: { generation },
    queryFn: ({ signal }) => {
      const option = extra.current;
      extra.current = undefined;
      return read(client, params, signal, qc.getQueryData<Snapshot>(key), option);
    },
  });
  useTopicInvalidation("notes.changed", [[method], ["notes.row"]], (event) => event.databases);
  // A fence may have only just been saved, before the index knows this is a database.
  useTopicInvalidation("notes.changed", [key], (event) => {
    const error = qc.getQueryState(key)?.error;
    return !event.databases && error instanceof RpcError && error.code === "notes.not_found";
  });
  return {
    loaded: query.data,
    error: query.error,
    loading: query.isFetching,
    more(option) {
      if (!ready || qc.isFetching({ queryKey: key }) || !query.data?.groups.some((g) => g.option === option && g.more))
        return;
      extra.current = option;
      void query.refetch({ cancelRefetch: false });
    },
    async reload() {
      if (!ready) return null;
      const answer = await query.refetch();
      return answer.isSuccess ? answer.data : null;
    },
  };
}
