import { type RpcClient, RpcError } from "./client";

export type MutationAttempt = {
  requestId: string;
  daemonId?: string;
  sentAt: number;
};
export function newAttempt(client: RpcClient, requestId: string = crypto.randomUUID()): MutationAttempt {
  return { requestId, daemonId: client.daemonId, sentAt: Date.now() };
}

/** Keep the first attempt's clock across disconnects. The daemon checks again on arrival. */
export function mutationOptions(client: RpcClient, attempt: MutationAttempt, retry: boolean) {
  const clientRequestId = attempt.requestId;
  if (attempt.daemonId !== client.daemonId) throw new RpcError(retry ? "result_unknown" : "cancelled");
  if (!retry) return { clientRequestId };
  const elapsed = Date.now() - attempt.sentAt;
  if (elapsed < 0 || elapsed >= 600_000) throw new RpcError("result_unknown");
  return { clientRequestId, retryOnly: true };
}

/** A refusal of the lookup says nothing about the earlier write. */
export function lookupRefused(code: string) {
  return [
    "cancelled",
    "request_capacity",
    "invalid_params",
    "hello_required",
    "method_not_found",
    "daemon_restarting",
  ].includes(code);
}

export function resultUncertain(error: unknown, lookup = false) {
  return (
    error instanceof RpcError &&
    (error.code === "connection_lost" || error.code === "result_unknown" || (lookup && lookupRefused(error.code)))
  );
}
