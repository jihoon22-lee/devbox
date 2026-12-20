import type { ClientStream } from "../src/rpc/client-streams";

/** Bounded terminal-output marker detection across transport chunks. */
export class MarkerScanner {
  private tail = "";
  private decoder = new TextDecoder();
  constructor(private marker: string) {}
  receive(bytes: Uint8Array): boolean {
    const text = this.tail + this.decoder.decode(bytes, { stream: true });
    const found = text.includes(this.marker);
    this.tail = text.slice(-4096);
    return found;
  }
}

export function percentile(samples: number[], fraction: number): number {
  if (!samples.length || samples.some((n) => !Number.isFinite(n) || n < 0)) throw new Error("Invalid samples");
  if (fraction <= 0 || fraction > 1) throw new Error("Invalid percentile");
  const sorted = [...samples].sort((a, b) => a - b);
  return sorted[Math.ceil(sorted.length * fraction) - 1]!;
}

type WaitFailure = "timer" | "ended" | "writeRejected";

export class EchoStopped extends Error {
  constructor(
    readonly reason: WaitFailure | "endedBeforeWrite",
    readonly elapsedMs: number | null,
    readonly otherData: boolean,
  ) {
    super(reason === "timer" ? "Echo timed out" : "Echo stopped");
  }
}

/** One outstanding byte; timestamp reception before ACK or screen drawing. */
export class ByteEcho {
  private ended = false;
  private pending?: {
    byte: number;
    started: number;
    otherData?: boolean;
    resolve: (ms: number) => void;
    reject: (e: Error) => void;
  };
  constructor(private now = () => performance.now()) {}
  receive(bytes: Uint8Array): void {
    const p = this.pending;
    if (!p) return;
    if (!bytes.includes(p.byte)) {
      if (bytes.length) p.otherData = true;
      return;
    }
    this.pending = undefined;
    p.resolve(this.now() - p.started);
  }
  fail(): void {
    this.ended = true;
    this.stop("ended");
  }
  private stop(reason: WaitFailure): void {
    const p = this.pending;
    if (!p) return;
    this.pending = undefined;
    p.reject(new EchoStopped(reason, Math.round(this.now() - p.started), !!p.otherData));
  }
  async send(stream: Pick<ClientStream, "write">, byte: number, timeout = 1000): Promise<number> {
    if (this.pending) throw new Error("Overlapping echo samples");
    if (this.ended) throw new EchoStopped("endedBeforeWrite", null, false);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      return await new Promise<number>((resolve, reject) => {
        const pending = { byte, started: this.now(), resolve, reject };
        this.pending = pending;
        timer = setTimeout(() => {
          if (this.pending === pending) this.stop("timer");
        }, timeout);
        try {
          stream.write(Uint8Array.of(byte), { throwOnFailure: true });
        } catch {
          // A synchronous onEnd may have already settled this wait.
          this.stop("writeRejected");
        }
      });
    } finally {
      clearTimeout(timer);
    }
  }
}

export type PingSample = { started: number; finished: number; ms: number };
export function floodVerdict(samples: PingSample[], started: number, finished: number, recoveryMs: number) {
  // Include every ping begun during output, even when its response arrives later.
  const during = samples.filter((s) => s.started >= started && s.started <= finished);
  if (during.length < 20) throw new Error(`Insufficient concurrent ping samples: ${during.length}`);
  const p95 = percentile(
    during.map((s) => s.ms),
    0.95,
  );
  return { samples: during, p95, recoveryMs, pass: p95 <= 100 && recoveryMs <= 1000 };
}
