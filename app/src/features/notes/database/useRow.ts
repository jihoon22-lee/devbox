import { useQuery } from "@tanstack/react-query";
import { useEffect, useMemo } from "react";
import type { RpcError } from "../../../rpc/client";
import type { RowOfNote } from "../../../rpc/gen/rpc";
import { useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useDocuments } from "../../documents/store";
import { noteKey } from "../notePaths";

/** Inspect only a closed front matter, never the body. */
export function noteFront(text: string) {
  if (!/^---\r?\n/.test(text)) return "";
  const end = /\n---(?:\r?\n|$)/.exec(text);
  return end ? text.slice(0, end.index + end[0].length) : "";
}

export function useRow(
  path: string,
  ask: boolean,
): { row?: RowOfNote; error: RpcError | null; reload(): Promise<RowOfNote | null> } {
  const { client, state, generation, qc } = useRpcSession();
  const params = useMemo(() => ({ at: { by: "path" as const, path } }), [path]);
  const key = useMemo(() => ["notes.row", params] as const, [params]);
  const ready = state === "ready" && ask;
  const read = useQuery<RowOfNote, RpcError>({
    queryKey: key,
    enabled: ready,
    // The observer can mount disabled while a document opens. Enabling it must
    // also read through the cache when another pane covers this subscription.
    staleTime: 0,
    retry: false,
    networkMode: "always",
    meta: { generation },
    queryFn: ({ signal }) => client.call("notes.row", params, { signal }),
  });
  useTopicInvalidation("notes.changed", [key], (event) => ask && event.databases);
  // A source edit is authoritative only once the document has been saved.
  useEffect(() => {
    if (!ready) return;
    const note = noteKey(path);
    const first = useDocuments.getState().find(note);
    let last = first?.state === "Clean" ? noteFront(first.text) : undefined;
    return useDocuments.subscribe((store) => {
      const doc = store.find(note);
      if (!doc || doc.state !== "Clean") return;
      const now = noteFront(doc.text);
      if (now === last) return;
      last = now;
      if (now) void qc.invalidateQueries({ queryKey: key, exact: true }, { cancelRefetch: false });
    });
  }, [ready, key, path, qc]);
  const reload = async () => {
    if (client.state !== "ready" || !ask) return null;
    const result = await read.refetch();
    return result.isSuccess ? result.data : null;
  };
  const row = ready && read.isSuccess && read.isFetchedAfterMount ? read.data : undefined;
  return { row: row?.row && row.row.path !== path ? undefined : row, error: read.error, reload };
}
