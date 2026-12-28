import type { RpcClient } from "../../../rpc/client";
import type { Store } from "./feedStore";
import { cursors } from "./resume";

// Observe both completions on the same microtask queue. A transport can
// drain several frames synchronously: the callback for a reply that came
// before its ACK must run before the ACK enables consumption.
function pending<T>(request: Promise<T>) {
  let confirmed = false;
  const reply = request.then(
    (value) => (confirmed ? value : undefined),
    (error: unknown) => {
      if (confirmed) throw error;
    },
  );
  return () => {
    queueMicrotask(() => {
      confirmed = true;
    });
    return reply;
  };
}

/** Both transports send frames in order. The daemon installs the listener
 * before accepting the next request on that channel. Overlap only reads of
 * an already held series, and consume them at its first subscription ACK. */
export function returnReads(client: RpcClient, store: Store) {
  const { timeline, id, asks, started } = store;
  const resume = cursors(timeline.items);
  if (!resume.length) return;
  const controller = new AbortController();
  const options = { signal: controller.signal };
  const rows = pending(
    client.call("agents.timeline", { id, afterChange: timeline.change, limit: 200, resume }, options),
  );
  const state = pending(client.call("agents.conversation", { id }, options));
  return {
    cancel: () => controller.abort(),
    state: (number: number) => (number === asks + 1 ? state() : undefined),
    rows: (after?: number) =>
      after === timeline.change && store.timeline === timeline && store.started === started + 1 ? rows() : undefined,
  };
}
