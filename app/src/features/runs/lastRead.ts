import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useRef } from "react";
import type { RpcError } from "../../rpc/client";

const kept = new WeakMap<QueryClient, Map<string, { data: unknown; readMs: number }>>();

/**
 * The last answer that could be read, and when. Kept beside the query: an answer that says "not
 * available" replaces the query's own data, and its rows must not go with it.
 */
export function useLastRead<T>(name: string, data: T | undefined, readMs: number): { data?: T; readMs?: number } {
  const qc = useQueryClient();
  const mine = kept.get(qc) ?? new Map<string, { data: unknown; readMs: number }>();
  kept.set(qc, mine);
  if (data !== undefined) mine.set(name, { data, readMs });
  return (mine.get(name) ?? {}) as { data?: T; readMs?: number };
}

/** The error of the last read that ended: a query without data forgets its error while it reads again. */
export function useReadError(query: { error: RpcError | null; data: unknown }): RpcError | undefined {
  const last = useRef<RpcError>(undefined);
  if (query.error) last.current = query.error;
  else if (query.data !== undefined) last.current = undefined;
  return last.current;
}
