import { useEffect, useReducer, useRef } from "react";
import { createStore, useStore } from "zustand";
import { type RpcClient, RpcError } from "../../rpc/client";
import type { RecheckRun, Run } from "../../rpc/gen/rpc";
import { mutationOptions } from "../../rpc/mutationAttempt";
import { type MutationIntent, useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";

// The session, not the lifetime of an expanded detail, owns an uncertain
// submission. Normal successes leave no row in the map.
type Receipt = { token: RecheckRun; intent: MutationIntent };

export const attemptKey = (run: Run) =>
  JSON.stringify([run.id, run.startedMs, run.attemptId, run.kind, run.defId, run.agentId, run.projectId]);

// Only the original attempt's local lookup boundary allows a new request.
// A server error or a lost lookup response can still be retried as a lookup.
function expired(client: RpcClient, receipt: Receipt) {
  try {
    mutationOptions(client, receipt.intent.attempt, true);
    return false;
  } catch (error) {
    return error instanceof RpcError && error.code === "result_unknown";
  }
}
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

export function useRecheck(run: Run, readOnly = false) {
  const { id } = run;
  const key = attemptKey(run);
  const { client } = useRpcSession();
  const welcome = client.welcomeCount;
  const store = registry(client);
  const busy = useStore(store, (s) => s.busy.has(id));
  const unknown = useStore(store, (s) => s.unknown.get(key));
  const other = useStore(store, (s) => {
    for (const [attempt, row] of s.unknown) if (row.token.runId === id && attempt !== key) return true;
    return false;
  });
  const retained = useRef<MutationIntent | null>(null);
  const mutation = useRpcMutation("runtime.recheck", retained);
  const [, checkClock] = useReducer((n: number) => n + 1, 0);
  const receipt = readOnly ? undefined : unknown;
  const unavailable = !!receipt && expired(client, receipt);
  useEffect(() => {
    if (!receipt || unavailable) return;
    const timer = setTimeout(checkClock, Math.max(0, receipt.intent.attempt.sentAt + 600_000 - Date.now()));
    return () => clearTimeout(timer);
  }, [receipt, unavailable]);

  const available = () =>
    !readOnly && client.state === "ready" && welcome === client.welcomeCount && !store.getState().busy.has(id);

  const forReview = () =>
    receipt && available() && store.getState().unknown.get(key) === receipt && expired(client, receipt)
      ? receipt
      : undefined;

  const setAside = (reviewed: Receipt) => {
    if (forReview() !== reviewed) return checkClock();
    const remaining = new Map(store.getState().unknown);
    remaining.delete(key);
    mutation.reset();
    store.setState({ unknown: remaining });
  };
  const submit = async (token: RecheckRun, lookup: boolean) => {
    const current = store.getState();
    if (!available() || token.runId !== id) return;
    const previous = current.unknown.get(key);
    if (lookup) {
      if (!receipt || previous !== receipt || receipt.token !== token) return;
      if (expired(client, receipt)) return checkClock();
    } else if (previous) return;
    store.setState({ busy: new Set(current.busy).add(id) });
    retained.current = previous?.intent ?? null;
    try {
      return await mutation.mutateAsync(token);
    } finally {
      const busy = new Set(store.getState().busy);
      const unknown = new Map(store.getState().unknown);
      busy.delete(id);
      if (retained.current?.ambiguous) unknown.set(key, { token, intent: retained.current });
      else unknown.delete(key);
      store.setState({ busy, unknown });
    }
  };
  // Another panel can release or replace this hook's uncertain attempt.
  const error = retained.current?.ambiguous && retained.current !== receipt?.intent ? null : mutation.error;
  return { busy, blocked: !!unknown, other, receipt, unavailable, submit, forReview, setAside, error };
}
