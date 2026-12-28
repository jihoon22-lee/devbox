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
  | { kind: "container"; shownId: string; params: ContainerActionParams };

export interface RunFailure {
  error: RpcError;
  action?: RunAction;
  /** The definition whose folder kept the run from starting. */
  moved?: { owner: RunOwner; id: string };
}

// Keep the row's exact ID across state changes and an undo that uses Docker's full ID.
function actionKey(action: RunAction) {
  return action.kind === "container" ? hashKey([action.kind, action.shownId, action.params.action]) : hashKey([action]);
}

function createRequests() {
  const state = createStore<{ busy: boolean; failed?: RunFailure }>(() => ({ busy: false }));
  const uncertain = new Map<string, { intent: MutationIntent; action: RunAction }>();
  // The list runs one action at a time. Its mutation hook borrows just that action's identity.
  const retained: { current: MutationIntent | null } = { current: null };
  const begin = (action: RunAction) => {
    if (state.getState().busy) return;
    const key = actionKey(action);
    const previous = uncertain.get(key);
    retained.current = previous?.intent ?? null;
    state.setState({ busy: true, failed: undefined });
    const finish = () => {
      // The RPC lookup requires the exact original params, even after another lost reply.
      if (retained.current?.ambiguous) {
        uncertain.set(key, { intent: retained.current, action: previous?.action ?? action });
      } else uncertain.delete(key);
      retained.current = null;
      state.setState({ busy: false });
    };
    return { previous: previous?.action, finish };
  };
  const release = (failure: RunFailure) => {
    const { busy, failed } = state.getState();
    if (busy || failed !== failure || !failure.action) return false;
    uncertain.delete(actionKey(failure.action));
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
