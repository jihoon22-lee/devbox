import type { QueryClient } from "@tanstack/react-query";
import type { Methods } from "../rpc/gen/rpc";
import { exactQuery, isInvalidationPending } from "../rpc/revisions";

type Read = "search.saved" | "secrets.list" | "secrets.status";

// A successful read can return the same object and timestamp. A cancelled one can
// revert to cached data. Require a new completed fetch, never the pre-save request.
export function afterSaveRead<M extends Read>(qc: QueryClient, method: M) {
  const key = [method, {}] as const;
  const before = exactQuery<Methods[M]["result"]>(qc, key);
  let updates = before?.state.dataUpdateCount ?? 0;
  const original = before && new WeakRef(before);
  // TanStack can join the initial pending read. Its promise disappears when it
  // settles. Count that update in advance unless the read fails or is cancelled.
  if (before?.state.fetchStatus === "fetching" && before.promise) {
    updates++;
    void before.promise.catch(() => {
      updates--;
    });
  }
  return () => {
    const query = exactQuery<Methods[M]["result"]>(qc, key);
    if (!query || isInvalidationPending(qc, key)) return;
    const state = query.state;
    if (state.status !== "success" || state.fetchStatus !== "idle" || state.isInvalidated) return;
    if (query === original?.deref() && state.dataUpdateCount <= updates) return;
    return state.data;
  };
}
