import { hashKey } from "@tanstack/react-query";
import { createStore } from "zustand";
import type { RpcClient, RpcError } from "../../rpc/client";
import type { ContainerActionParams, Definition, RunOwner } from "../../rpc/gen/rpc";
import type { MutationIntent } from "../../rpc/query";

export type RunAction =
  | { kind: "stop"; runId: string }
  | { kind: "start"; owner: RunOwner; id: string }
  | { kind: "remove"; owner: RunOwner; id: string; expected: Definition }
  | { kind: "restart"; owner: RunOwner; id: string; runId: string }
  | { kind: "container"; params: ContainerActionParams };

export interface RunFailure {
  error: RpcError;
  action?: RunAction;
  /** The definition whose folder kept the run from starting. */
  moved?: { owner: RunOwner; id: string };
}

function createRequests() {
  const state = createStore<{ busy: boolean; failed?: RunFailure }>(() => ({ busy: false }));
  const uncertain = new Map<string, MutationIntent>();
  // The list runs one action at a time. Its mutation hook borrows just that action's identity.
  const retained: { current: MutationIntent | null } = { current: null };
  const begin = (action: RunAction) => {
    if (state.getState().busy) return;
    const key = hashKey([action]);
    retained.current = uncertain.get(key) ?? null;
    state.setState({ busy: true, failed: undefined });
    return () => {
      if (retained.current?.ambiguous) uncertain.set(key, retained.current);
      else uncertain.delete(key);
      retained.current = null;
      state.setState({ busy: false });
    };
  };
  const release = (failure: RunFailure) => {
    const { busy, failed } = state.getState();
    if (busy || failed !== failure || !failure.action) return false;
    uncertain.delete(hashKey([failure.action]));
    state.setState({ failed: undefined });
    return true;
  };
  return { state, retained, begin, release };
}

// Leaving the section cannot release an outstanding request. A different client owns its own list.
const clients = new WeakMap<RpcClient, ReturnType<typeof createRequests>>();
export function runRequests(client: RpcClient) {
  let requests = clients.get(client);
  if (!requests) {
    requests = createRequests();
    clients.set(client, requests);
  }
  return requests;
}
