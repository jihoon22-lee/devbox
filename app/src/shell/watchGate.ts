import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { GateStatus } from "./ConnectionGate";

export type GateListener = (status: GateStatus | null) => void;

// Listen first so a change made while the snapshot is in flight cannot be lost.
export function watchGate(publish: GateListener) {
  let latest: GateStatus | undefined;
  let off: (() => void) | undefined;
  let disposed = false;
  const receive = (value: GateStatus) => {
    if (disposed || !/^\d+$/.test(value.revision)) return;
    if (latest && BigInt(value.revision) <= BigInt(latest.revision)) return;
    latest = value;
    if (off) publish(value);
  };
  void (async () => {
    try {
      off = await listen<GateStatus>("devbox://gate", ({ payload }) => receive(payload));
      if (disposed) {
        off();
        return;
      }
      if (latest) publish(latest);
      receive(await invoke<GateStatus>("gate_status"));
    } catch {
      if (!disposed && (!off || !latest)) publish(null);
    }
  })();
  return () => {
    disposed = true;
    off?.();
  };
}
