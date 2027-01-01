import { useRef } from "react";
import { createStore, useStore } from "zustand";
import type { RpcClient } from "../../rpc/client";
import type { RecheckRun } from "../../rpc/gen/rpc";
import { type MutationIntent, useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";

// The session, not the lifetime of an expanded detail, owns an uncertain
// submission. Normal successes leave no row in the map.
type Receipt = { token: RecheckRun; intent: MutationIntent };
function createRegistry() {
  return createStore<{ busy: Set<string>; unknown: Map<string, Receipt> }>(() => ({
    busy: new Set(),
    unknown: new Map(),
  }));
}
const registries = new WeakMap<RpcClient, ReturnType<typeof createRegistry>>();
function registry(client: RpcClient) {
  const current = registries.get(client);
  if (current) return current;
  const next = createRegistry();
  registries.set(client, next);
  return next;
}

export function useRecheck(id: string) {
  const { client } = useRpcSession();
  const store = registry(client);
  const busy = useStore(store, (s) => s.busy.has(id));
  const unknown = useStore(store, (s) => s.unknown.get(id));
  const retained = useRef<MutationIntent | null>(null);
  const mutation = useRpcMutation("runtime.recheck", retained);
  const submit = async (token: RecheckRun, lookup: boolean) => {
    const current = store.getState();
    if (current.busy.has(id) || token.runId !== id) return;
    const previous = current.unknown.get(id);
    if (lookup ? previous?.token !== token : !!previous) return;
    store.setState({ busy: new Set(current.busy).add(id) });
    retained.current = previous?.intent ?? null;
    try {
      return await mutation.mutateAsync(token);
    } finally {
      const busy = new Set(store.getState().busy);
      const unknown = new Map(store.getState().unknown);
      busy.delete(id);
      if (retained.current?.ambiguous) unknown.set(id, { token, intent: retained.current });
      else unknown.delete(id);
      store.setState({ busy, unknown });
    }
  };
  return { busy, unknown, submit, error: mutation.error };
}
