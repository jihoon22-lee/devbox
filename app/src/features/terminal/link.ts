import { type RpcClient, RpcError } from "../../rpc/client";
import type { ClientStream } from "../../rpc/client-streams";

export interface TerminalSink {
  write(data: Uint8Array, done: () => void): void;
  reset(): void | Promise<void>;
  resize?(cols: number, rows: number): void;
}
export type LinkState = "connecting" | "live" | "lost" | "ended";
interface Options {
  id: string;
  readOnly: boolean;
  sink: TerminalSink;
  onState(state: LinkState, recovering: boolean): void;
  onInputDropped(reason: "connection" | "composition"): void;
  onInputUnconfirmed?(): void;
}
interface Attachment {
  closed: boolean;
  controller: AbortController;
  stream?: ClientStream;
  cols: number;
  rows: number;
  /** The attach result: this daemon's tmux carries Shift+Enter as an extended key. */
  extendedKeys?: boolean;
}

/** Owns one terminal attachment; rendering completion returns that attachment's credit. */
export class TerminalLink {
  private state?: LinkState;
  private recovering = false;
  private attachment?: Attachment;
  private cols = 80;
  private rows = 24;
  private started = false;
  private disposed = false;
  private attached = false;
  private pending = new Set<Promise<void>>();
  private warned = false;
  private recoveries = 1;
  private resizeTimer?: ReturnType<typeof setTimeout>;
  private recoveryTimer?: ReturnType<typeof setTimeout>;
  private off: () => void;
  constructor(
    private client: RpcClient,
    private options: Options,
  ) {
    this.off = client.onState((state) => {
      if (!this.started || this.disposed || this.state === "ended") return;
      if (state !== "ready") {
        this.invalidate();
        this.setState("lost", state === "reconnecting" || state === "connecting");
        return;
      }
      this.recoveries = 1;
      void this.attach(this.attached);
    });
  }
  async open(cols: number, rows: number): Promise<void> {
    if (this.disposed || this.state === "ended") return;
    this.cols = cols;
    this.rows = rows;
    this.started = true;
    this.recoveries = 1;
    if (this.client.state !== "ready") {
      this.invalidate();
      this.setState(
        this.client.state === "versionMismatch" ? "lost" : "connecting",
        this.client.state === "reconnecting",
      );
      return;
    }
    await this.attach(this.attached);
  }
  /** Whether Shift+Enter may go out as an extended key: the live attachment's tmux is 3.5+. */
  get extendedKeys(): boolean {
    return this.state === "live" && this.attachment?.extendedKeys === true;
  }
  /** An opaque identity for deferred input. Stream IDs can repeat across connections. */
  get inputTarget(): object | undefined {
    const a = this.attachment;
    return !this.options.readOnly && this.state === "live" && a?.stream && this.current(a) ? a : undefined;
  }
  /** Uint8Array preserves xterm onBinary input; strings use UTF-8. */
  input(text: string | Uint8Array): void {
    if (this.disposed || this.options.readOnly) return;
    const a = this.attachment;
    if (!a?.stream || !this.inputTarget) {
      this.inputDropped();
      return;
    }
    try {
      a.stream.write(typeof text === "string" ? new TextEncoder().encode(text) : text);
      if (!this.current(a)) this.inputDropped();
      else if (text === "\r" || text === "\n") this.warned = false;
    } catch {
      this.invalidate();
      this.setState("lost");
      this.inputDropped();
    }
  }
  /** Delayed IME input can report a drop even after the attachment recovers. */
  inputDropped(reason: "connection" | "composition" = "connection"): void {
    if (!this.started || this.state === "ended" || this.warned || this.disposed) return;
    this.warned = true;
    this.options.onInputDropped(this.inputTarget ? reason : "connection");
  }
  resize(cols: number, rows: number): void {
    if (this.disposed) return;
    this.cols = cols;
    this.rows = rows;
    this.scheduleResize();
  }
  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.off();
    this.invalidate(true);
  }
  /** Stop recovery and input now, then wait for pending input and late
   * attachments to finish closing. A subsequent open starts with a fresh screen. */
  async suspend(): Promise<void> {
    this.started = false;
    // The next writer must publish its own connecting state and input warning
    // even if the previous writer never reached live.
    if (this.state !== "ended") this.state = undefined;
    this.warned = false;
    this.invalidate(true);
    // A late open can queue another close while we wait for its stream ID.
    while (this.pending.size) await Promise.allSettled(this.pending);
  }
  private track(work: Promise<void>) {
    this.pending.add(work);
    const remove = () => this.pending.delete(work);
    void work.then(remove, remove);
    return work;
  }
  private current(a: Attachment): boolean {
    return !this.disposed && this.attachment === a && !a.closed;
  }
  private setState(state: LinkState, recovering = false): void {
    // A rejected attach can cancel a probe scheduled by its own early onEnd.
    if (this.disposed || (this.state === state && this.recovering === recovering)) return;
    // A late IME callback and earlier dropped input share one warning per outage.
    if (this.state === "live") this.warned = false;
    this.state = state;
    this.recovering = recovering;
    this.options.onState(state, recovering);
  }
  private clearTimers(): void {
    if (this.resizeTimer !== undefined) clearTimeout(this.resizeTimer);
    if (this.recoveryTimer !== undefined) clearTimeout(this.recoveryTimer);
    this.resizeTimer = undefined;
    this.recoveryTimer = undefined;
  }
  private close(stream: ClientStream | undefined, drain = false): void {
    try {
      if (!this.options.readOnly && stream?.endAndWait) {
        this.track(stream.endAndWait({ drain }).catch(() => this.options.onInputUnconfirmed?.()));
      } else stream?.end();
    } catch {
      /* Already disconnected. */
    }
  }
  private invalidate(drain = false): void {
    this.clearTimers();
    const old = this.attachment;
    this.attachment = undefined;
    if (!old) return;
    old.closed = true;
    old.controller.abort();
    this.close(old.stream, drain);
  }
  private attachmentLost(a: Attachment): void {
    if (!this.current(a)) return;
    a.closed = true;
    this.clearTimers();
    // A failed resize may never receive FIN. Retire the stream before probing,
    // even when the retry is spent. end() can synchronously reset the connection.
    const stream = a.stream;
    a.stream = undefined;
    this.close(stream);
    if (this.attachment !== a) return;
    this.setState("lost", this.recoveries > 0);
    // RpcClient resets streams before publishing reconnecting. Defer the decision.
    // One probe per connection/open detects not_found without looping on repeated EOF.
    if (this.disposed || this.attachment !== a || !this.recoveries) return;
    this.recoveryTimer = setTimeout(() => {
      this.recoveryTimer = undefined;
      if (this.disposed || this.attachment !== a || this.client.state !== "ready" || this.state === "ended") return;
      this.recoveries--;
      void this.attach(true);
    }, 100);
  }
  private async attach(reset: boolean): Promise<void> {
    this.invalidate();
    const a: Attachment = { controller: new AbortController(), closed: false, cols: this.cols, rows: this.rows };
    this.attachment = a;
    this.setState("connecting", reset);
    if (!this.current(a)) return;
    if (reset) {
      try {
        const drained = this.options.sink.reset();
        if (drained) await drained;
      } catch {
        if (!this.current(a)) return;
        a.closed = true;
        this.setState("lost");
        return;
      }
      if (!this.current(a)) return;
    }
    // Only an actual RPC can still return a stream after suspension.
    await this.track(this.attachNow(a));
  }
  private async attachNow(a: Attachment): Promise<void> {
    this.attached = true;
    try {
      const stream = await this.client.openStream(
        "terminal.attach",
        {
          id: this.options.id,
          cols: a.cols,
          rows: a.rows,
          readOnly: this.options.readOnly,
        },
        {
          signal: a.controller.signal,
          onOpened: ({ cols, rows, extendedKeys }) => {
            if (!this.current(a)) return;
            a.extendedKeys = extendedKeys;
            if (!this.options.readOnly) return;
            if (
              !Number.isInteger(cols) ||
              !Number.isInteger(rows) ||
              cols < 1 ||
              rows < 1 ||
              cols > 65535 ||
              rows > 65535
            )
              throw new Error("Invalid terminal grid");
            this.options.sink.resize?.(cols, rows);
          },
          onData: (data, ack) => {
            if (!this.current(a)) return;
            let done = false;
            try {
              this.options.sink.write(data, () => {
                if (done || !this.current(a)) return;
                done = true;
                ack();
              });
            } catch {
              if (!this.current(a)) return;
              // Detach before close so a later suspend only waits for the tracked close.
              this.invalidate();
              this.setState("lost");
            }
          },
          onEnd: () => this.attachmentLost(a),
        },
      );
      if (!this.current(a)) {
        this.close(stream);
        return;
      }
      a.stream = stream;
      this.setState("live");
      if (this.current(a) && (a.cols !== this.cols || a.rows !== this.rows)) this.scheduleResize();
    } catch (error) {
      // onEnd can precede rejection, so identity (not closed) determines ownership.
      if (this.disposed || this.attachment !== a) return;
      a.closed = true;
      this.clearTimers();
      this.setState(error instanceof RpcError && error.code === "terminal.not_found" ? "ended" : "lost");
    }
  }
  private scheduleResize(): void {
    if (this.resizeTimer !== undefined) clearTimeout(this.resizeTimer);
    this.resizeTimer = undefined;
    const a = this.attachment;
    if (this.options.readOnly || !a?.stream || !this.current(a) || this.state !== "live") return;
    this.resizeTimer = setTimeout(async () => {
      this.resizeTimer = undefined;
      if (!this.current(a) || !a.stream || this.state !== "live") return;
      try {
        await this.client.call("terminal.resize", { streamId: a.stream.streamId, cols: this.cols, rows: this.rows });
      } catch {
        // Here terminal.not_found refers to a stream. Only attach can confirm session loss.
        this.attachmentLost(a);
      }
    }, 100);
  }
}
