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

export function resultUncertain(error: unknown) {
  return error instanceof RpcError && (error.code === "connection_lost" || error.code === "result_unknown");
}
