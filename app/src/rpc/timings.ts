/** Numeric, in-memory samples owned by one renderer. Sort only when someone asks. */
export class LatencyWindow {
  private values: number[] = [];
  private count = 0;

  add(ms: number) {
    if (!Number.isFinite(ms) || ms < 0) return;
    this.values[this.count++ % 256] = ms;
  }

  snapshot() {
    const ordered = this.values.slice().sort((a, b) => a - b);
    const samples = ordered.length;
    const rank = (p: number) => ordered[Math.ceil(samples * p) - 1] ?? null;
    return { succeeded: this.count, samples, p50Ms: rank(0.5), p95Ms: rank(0.95) };
  }
}

export type Outcome = "success" | "failure" | "cancelled";

export class RpcTimings {
  private latency = new LatencyWindow();
  private failed = 0;
  private cancelled = 0;
  private firstReadyMs: number | null = null;
  private disconnectedAt: number | null = null;
  private disconnects = 0;
  private reconnects = 0;
  private lastRecoveryMs: number | null = null;

  finish(started: number, outcome: Outcome) {
    if (outcome === "success") this.latency.add(performance.now() - started);
    else if (outcome === "cancelled") this.cancelled++;
    else this.failed++;
  }

  ready() {
    const now = performance.now();
    this.firstReadyMs ??= now;
    if (this.disconnectedAt !== null) {
      this.lastRecoveryMs = Math.max(0, now - this.disconnectedAt);
      this.reconnects++;
      this.disconnectedAt = null;
    }
  }

  disconnected() {
    if (this.disconnectedAt !== null) return;
    this.disconnects++;
    this.disconnectedAt = performance.now();
  }

  stop() {
    this.disconnectedAt = null;
  }

  snapshot() {
    return {
      rpc: { ...this.latency.snapshot(), failed: this.failed, cancelled: this.cancelled },
      connection: {
        firstReadyMs: this.firstReadyMs,
        disconnects: this.disconnects,
        reconnects: this.reconnects,
        lastRecoveryMs: this.lastRecoveryMs,
      },
    };
  }
}
