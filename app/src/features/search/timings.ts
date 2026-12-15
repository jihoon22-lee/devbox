import type { RpcClient } from "../../rpc/client";
import type { Scope } from "../../rpc/gen/rpc";
import { LatencyWindow } from "../../rpc/timings";

type Entry = { latency: LatencyWindow; lastMs: number };
const history = new WeakMap<RpcClient, Map<string, Entry>>();

function entries(client: RpcClient) {
  const existing = history.get(client);
  if (existing) return existing;
  const store = new Map<string, Entry>();
  history.set(client, store);
  client.onReset(() => store.clear());
  return store;
}

// One span covers every selected scope through the final decoded chunk.
// A request covering multiple projects cannot be split into per-project costs.
function scopeId(scopes: Scope[], ids: string[] | null) {
  if (scopes.every((scope) => scope === "notes")) return ":notes";
  if (ids === null) return ":all";
  if (ids.length > 1) return ":multiple";
  const id = ids[0];
  return typeof id === "string" && /^[A-Za-z0-9_-]{1,128}$/.test(id) ? id : undefined;
}

export function recordSearch(client: RpcClient, scopes: Scope[], ids: string[] | null, ms: number) {
  if (!Number.isFinite(ms) || ms < 0) return;
  const id = scopeId(scopes, ids);
  if (!id) return;
  const store = entries(client);
  const latency = store.get(id)?.latency ?? new LatencyWindow();
  latency.add(ms);
  store.delete(id);
  store.set(id, { latency, lastMs: ms });
  if (store.size > 64) {
    const oldest = store.keys().next().value;
    if (oldest !== undefined) store.delete(oldest);
  }
}

export function searchTimings(client: RpcClient) {
  return Array.from(history.get(client) ?? [], ([id, entry]) => ({
    id,
    lastMs: entry.lastMs,
    ...entry.latency.snapshot(),
  })).reverse();
}
