import {
  hashKey,
  partialMatchKey,
  type Query,
  type QueryClient,
  type QueryKey,
  replaceEqualDeep,
} from "@tanstack/react-query";
import type { Methods } from "./gen/rpc";

export function compareRev(a: string, b: string): number {
  const x = BigInt(a),
    y = BigInt(b);
  return x < y ? -1 : x > y ? 1 : 0;
}
export function revOf(data: unknown): string | undefined {
  return data !== null && typeof data === "object" && "rev" in data && typeof data.rev === "string"
    ? data.rev
    : undefined;
}
/** Runs at Query's commit boundary, including responses racing with cache writes. */
export function shareByRevision(old: unknown, incoming: unknown): unknown {
  const before = revOf(old),
    after = revOf(incoming);
  if (before !== undefined && after !== undefined && compareRev(after, before) <= 0) return old;
  return replaceEqualDeep(old, incoming);
}
/** A read can finish after a newer grant or revocation has reached this window.
 * A matching settings version can still have a new budget or target status. */
export function shareDelegation(old: unknown, incoming: unknown): unknown {
  type Settings = Methods["agents.delegation"]["result"];
  const before = old as Settings | undefined;
  const after = incoming as Settings;
  return before && before.version > after.version ? old : replaceEqualDeep(old, incoming);
}
/** DefineResult is a partial upsert at its saved rev. The following complete
 * runtime.list snapshot must replace its stale trust/runs at that same rev. */
export function shareRuntimeList(old: unknown, incoming: unknown): unknown {
  const before = revOf(old),
    after = revOf(incoming);
  if (before !== undefined && after !== undefined && compareRev(after, before) < 0) return old;
  return replaceEqualDeep(old, incoming);
}
/** tmux observations can change independently of terminal row revisions. */
export function shareTerminalLive(old: unknown, incoming: unknown): unknown {
  const before = revOf(old),
    after = revOf(incoming);
  if (before === undefined || after === undefined || compareRev(after, before) !== 0)
    return shareByRevision(old, incoming);
  const cached = old as Methods["terminal.list"]["result"];
  const observed = incoming as Methods["terminal.list"]["result"];
  const live = new Map(observed.items.map((session) => [session.id, session]));
  return replaceEqualDeep(old, {
    ...cached,
    items: cached.items.map((session) => {
      const current = live.get(session.id);
      if (!current) return session;
      // A key left behind, even as `undefined`, would keep the old folder or a new identity.
      const { currentPath: _, ...row } = { ...session, alive: current.alive, command: current.command };
      return current.currentPath === undefined ? row : { ...row, currentPath: current.currentPath };
    }),
  });
}
export function setIfNewer(qc: QueryClient, key: QueryKey, data: unknown): void {
  qc.setQueryData(key, (old: unknown) => shareByRevision(old, data));
}

/** Use the same index as getQueryState, and reject a custom hash that aliases another RPC key. */
export function exactQuery<T = unknown>(qc: QueryClient, key: QueryKey) {
  const { queryHash } = qc.defaultQueryOptions({ queryKey: key });
  const query = qc.getQueryCache().get<T>(queryHash);
  return query && hashKey(query.queryKey) === hashKey(key) ? query : undefined;
}

// A settling response can clear isInvalidated during cancellation. Keep synchronous
// confirmation checks fenced until invalidateQueries takes over, even across overlapping events.
const pendingInvalidations = new WeakMap<Query, symbol>();
export function isInvalidationPending(qc: QueryClient, key: QueryKey) {
  const query = exactQuery(qc, key);
  return !!query && pendingInvalidations.has(query);
}

export async function invalidateIfNewer(
  qc: QueryClient,
  keys: readonly QueryKey[],
  eventRev: string | null,
  covered: readonly QueryKey[] = [],
): Promise<void> {
  // Match each concrete query once: a project-specific key may overlap a
  // partial filter (e.g. all latest-run queries) from another subscription.
  const matches = new Set(
    qc
      .getQueryCache()
      .getAll()
      .filter((query) => {
        const matchesKey = (key: QueryKey) => partialMatchKey(query.queryKey, key);
        if (!keys.some(matchesKey)) return false;
        // A duplicate event or a new observer can recover a failed or cancelled refresh.
        const interrupted =
          query.state.fetchStatus === "idle" && (query.state.status === "error" || query.state.isInvalidated);
        if (!interrupted && covered.some(matchesKey)) return false;
        const cached = revOf(query.state.data);
        return eventRev === null || cached === undefined || compareRev(cached, eventRev) < 0;
      }),
  );
  if (!matches.size) return;
  // Fence even pending first reads. Keep the same query identities across cancellation
  // so an old subscription cannot restart a replacement cache after a daemon reset.
  const predicate = (query: Query) => matches.has(query);
  const token = Symbol();
  for (const query of matches) pendingInvalidations.set(query, token);
  try {
    await qc.cancelQueries({ predicate });
  } finally {
    for (const query of matches) {
      if (pendingInvalidations.get(query) === token) pendingInvalidations.delete(query);
    }
  }
  // A read started after cancellation (e.g. by a queued event after the ACK) already covers this gap.
  await qc.invalidateQueries({ predicate }, { cancelRefetch: false });
}
