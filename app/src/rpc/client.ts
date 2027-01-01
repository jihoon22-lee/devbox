import { type ClientStream, ClientStreams, type InputWrites, type StreamHandlers } from "./client-streams";
import { FRAME, FRAME_HEADER_BYTES, jsonFrame, validateFrame } from "./frame";
import type { Methods, RpcErrorCode, Topics } from "./gen/rpc";
import { parseServerMessage, type ServerMessage } from "./server-message";
import { type Outcome, RpcTimings } from "./timings";
export type TransportState = "connecting" | "open" | "closed";
export interface Transport {
  connect(): void;
  close(): void;
  /** Drop the current connection and retry with backoff. */
  reconnect?(): void;
  send(frame: Uint8Array, input?: InputWrites): void;
  /** Capture the writer before input or close can synchronously disconnect it. */
  trackClose?(): (() => Promise<void>) | undefined;
  onFrame(cb: (frame: Uint8Array) => void): () => void;
  onState(cb: (state: TransportState) => void): () => void;
}
export type ClientState = "connecting" | "ready" | "reconnecting" | "versionMismatch";
type StreamMethod = { [M in keyof Methods]: Methods[M]["kind"] extends "stream" ? M : never }[keyof Methods];
export type ErrorCode = RpcErrorCode | "connection_lost";
export class RpcError extends Error {
  constructor(
    readonly code: ErrorCode,
    readonly detail?: unknown,
    readonly diagnosticId?: string,
  ) {
    super(code);
    this.name = "RpcError";
  }
}
type Pending = {
  resolve: (v: unknown) => void;
  reject: (e: RpcError) => void;
  cleanup?: () => void;
  subKey?: number;
  firstRegistration?: boolean;
  started?: number;
};
type Sub = {
  topic: string;
  onEvent: (rev: string, payload: unknown) => void;
  onResync: () => void;
  onFirstAck?: () => void;
  resyncOnSubscribe?: boolean;
  subId?: number;
  retryTimer?: ReturnType<typeof setTimeout>;
  retryAttempt?: number;
  failed?: boolean;
  rejected?: boolean;
};
const PERMANENT_SUBSCRIBE_ERRORS: ReadonlySet<string> = new Set([
  "method_not_found",
  "not_found",
  "invalid_params",
  "unauthorized",
  "forbidden",
]);
function notify(cb: () => void): void {
  try {
    cb();
  } catch (error) {
    console.error("RPC listener failed", error);
  }
}
export class RpcClient {
  state: ClientState = "connecting";
  /** Connection attempts that timed out or closed before their Welcome, since the last Welcome. */
  failedAttempts = 0;
  /** Monotonic count of valid Welcome handshakes seen by this client. */
  welcomeCount = 0;
  daemonId?: string;
  daemonVersion?: string;
  private streams = new ClientStreams((frame, input) => this.sendRaw(frame, input));
  private nextId = 1;
  private nextSubKey = 1;
  private pending = new Map<number, Pending>();
  private subs = new Map<number, Sub>();
  private bySubId = new Map<number, number>();
  private timings = new RpcTimings();
  private stateCbs = new Set<(s: ClientState) => void>();
  private attemptCbs = new Set<(failed: number) => void>();
  private welcomeCbs = new Set<(count: number) => void>();
  private resetCbs = new Set<() => void>();
  private offs: (() => void)[] = [];
  private retryTimer?: ReturnType<typeof setTimeout>;
  private welcomeTimer?: ReturnType<typeof setTimeout>;
  private connectionEpoch = 0;
  private retryAttempt = 0;
  private running = false;
  private live = false;
  private welcomed = false;
  private supportsLookup = false;
  private registering = false;
  private everReady = false;
  private restoring = false;
  constructor(
    private transport: Transport,
    private opts: { version: string; instance: string; client: "app" | "dev" | "test" },
  ) {}
  get instance() {
    return this.opts.instance;
  }
  start(): void {
    if (this.running || this.state === "versionMismatch") return;
    this.running = true;
    this.offs = [
      this.transport.onFrame((raw) => this.onFrame(raw)),
      this.transport.onState((s) => {
        if (!this.running) return;
        if (s === "open" && !this.live) {
          if (this.retryTimer !== undefined) clearTimeout(this.retryTimer);
          this.retryTimer = undefined;
          this.live = true;
          const epoch = ++this.connectionEpoch;
          // Arm before send: an in-process transport can synchronously return Welcome.
          this.welcomeTimer = setTimeout(() => {
            if (epoch !== this.connectionEpoch || !this.running || !this.live || this.welcomed) return;
            this.failConnection();
          }, 5000);
          this.send({
            type: "hello",
            version: this.opts.version,
            protocol: 1,
            supportsLookup: true,
            client: this.opts.client,
            instance: this.opts.instance,
          });
        } else if (s === "closed") this.onClosed();
      }),
    ];
    try {
      this.transport.connect();
    } catch {
      this.failConnection();
    }
  }
  stop(): void {
    if (!this.running) return;
    this.running = false;
    this.timings.stop();
    if (this.retryTimer !== undefined) clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    this.retryAttempt = 0;
    for (const off of this.offs) off();
    this.offs = [];
    this.onClosed();
    this.transport.close();
  }
  diagnostics() {
    const requested = this.subs.size;
    const active = this.bySubId.size;
    let rejected = 0;
    for (const sub of this.subs.values()) if (sub.rejected) rejected++;
    return {
      ...this.timings.snapshot(),
      subscriptions: { requested, active, waiting: requested - active - rejected, rejected },
    };
  }
  onState(cb: (s: ClientState) => void): () => void {
    this.stateCbs.add(cb);
    return () => {
      this.stateCbs.delete(cb);
    };
  }
  onFailedAttempts(cb: (failed: number) => void): () => void {
    this.attemptCbs.add(cb);
    return () => {
      this.attemptCbs.delete(cb);
    };
  }
  onWelcome(cb: (count: number) => void): () => void {
    this.welcomeCbs.add(cb);
    return () => {
      this.welcomeCbs.delete(cb);
    };
  }
  onReset(cb: () => void): () => void {
    this.resetCbs.add(cb);
    return () => {
      this.resetCbs.delete(cb);
    };
  }
  call<M extends keyof Methods>(
    method: M,
    params: Methods[M]["params"],
    opts: { clientRequestId?: string; retryOnly?: boolean; signal?: AbortSignal } = {},
  ): Promise<Methods[M]["result"]> {
    if (opts.signal?.aborted) return Promise.reject(new RpcError("cancelled"));
    if (!this.running || !this.live || !this.welcomed || this.state !== "ready")
      return Promise.reject(new RpcError("connection_lost"));
    // The version alone cannot distinguish an older daemon built from the same release branch.
    if (opts.retryOnly && (!this.supportsLookup || !opts.clientRequestId))
      return Promise.reject(new RpcError("result_unknown"));
    const id = this.allocateId();
    const epoch = this.connectionEpoch;
    const probe =
      method === "system.performance" ||
      (method === "runtime.summary" && "storage" in params && params.storage === true);
    return new Promise((resolve, reject) => {
      let cancelDeadline: ReturnType<typeof setTimeout> | undefined;
      const abort = () => {
        // onClosed owns these pending calls, even if a listener has already reconnected.
        if (epoch !== this.connectionEpoch) return;
        // A read-only CPU probe or input receipt can be forgotten even without a reply.
        // Keep cooperative cancellation elsewhere: a mutation may still commit.
        if (probe || method === "terminal.wait_input") this.take(id, "cancelled")?.reject(new RpcError("cancelled"));
        // A cancelled attach may have just succeeded. Keep its response so
        // the view can close the numbered stream. If neither acknowledgement
        // nor result arrives, release the old channel before another writer.
        if (method === "terminal.attach") cancelDeadline = setTimeout(() => this.failConnection(), 10_000);
        this.send({ type: "cancel", id });
      };
      this.pending.set(id, {
        // The diagnostic query deliberately waits to measure process CPU.
        started: probe ? undefined : performance.now(),
        resolve: resolve as (v: unknown) => void,
        reject,
        cleanup: () => {
          if (cancelDeadline !== undefined) clearTimeout(cancelDeadline);
          opts.signal?.removeEventListener("abort", abort);
        },
      });
      opts.signal?.addEventListener("abort", abort, { once: true });
      if (method === "terminal.wait_input") cancelDeadline = setTimeout(abort, 10_000);
      this.send({
        type: opts.retryOnly ? "lookup" : "request",
        id,
        method,
        params,
        ...(opts.clientRequestId !== undefined ? { clientRequestId: opts.clientRequestId } : {}),
      });
    });
  }
  async openStream<M extends StreamMethod>(
    method: M,
    params: Methods[M]["params"],
    handlers: StreamHandlers & { signal?: AbortSignal; onOpened?(result: Methods[M]["result"]): void },
  ): Promise<ClientStream & { result: Methods[M]["result"] }> {
    if (!this.running || !this.live || !this.welcomed || this.state !== "ready") throw new RpcError("connection_lost");
    const epoch = this.connectionEpoch;
    const writer = method === "terminal.attach" && "readOnly" in params && !params.readOnly;
    const waitForClose = writer && this.transport.trackClose?.();
    const entry = this.streams.begin(handlers);
    if (waitForClose) entry.input = { pending: 0 };
    try {
      let result: Methods[M]["result"];
      try {
        result = await this.call(method, params, { signal: handlers.signal });
      } catch (error) {
        this.streams.reject(entry);
        throw error;
      }
      if (epoch !== this.connectionEpoch || !this.streams.current(entry)) throw new RpcError("connection_lost");
      // Apply attachment metadata before synchronous early data replay.
      try {
        handlers.onOpened?.(result);
      } catch (error) {
        this.streams.reject(entry);
        this.failConnection(); // The remote stream exists even without buffered early data.
        throw error;
      }
      if (epoch !== this.connectionEpoch || !this.streams.current(entry)) throw new RpcError("connection_lost");
      let stream: ClientStream;
      try {
        stream = this.streams.attach(entry, result);
      } catch {
        this.failConnection();
        throw new RpcError("connection_lost");
      }
      // Callbacks while replaying early data may close the connection synchronously.
      if (epoch !== this.connectionEpoch) throw new RpcError("connection_lost");
      const canDrain = writer && "inputDrain" in result && result.inputDrain === true;
      if (!waitForClose && !canDrain) return { ...stream, result };
      const close = async (drain: boolean) => {
        let deadline: ReturnType<typeof setTimeout> | undefined;
        try {
          const signal = canDrain && drain && this.streams.endInput(entry);
          if (signal) {
            // The queued input, receipt and native close share one write deadline.
            // A replacement connection must never pay for the previous sender's timeout.
            if (waitForClose) {
              deadline = setTimeout(() => {
                if (epoch === this.connectionEpoch) this.failConnection();
              }, 10_000);
            }
            const reply = await this.call("terminal.wait_input", { streamId: stream.streamId }, { signal });
            if (reply?.drained !== true) throw new RpcError("result_unknown");
          }
        } finally {
          const unwatch = this.streams.watchClosingInput(entry);
          try {
            stream.end();
            if (waitForClose) await waitForClose();
          } finally {
            unwatch?.();
            if (deadline !== undefined) clearTimeout(deadline);
          }
        }
        // Report a lost stream or discarded data only after the old native lease is safe to release.
        if (entry.interruptedInput || entry.input?.pending) throw new RpcError("result_unknown");
      };
      let closing: Promise<void> | undefined;
      return {
        ...stream,
        result,
        endAndWait: ({ drain = true } = {}) => {
          if (closing) return closing;
          // Publish the shared promise before send can synchronously reenter through onEnd.
          let start!: (work: Promise<void>) => void;
          closing = new Promise<void>((resolve) => {
            start = resolve;
          });
          start(close(drain));
          return closing;
        },
      };
    } finally {
      // A cancelled open may lose its connection before receiving a stream ID.
      if (waitForClose && epoch !== this.connectionEpoch) await waitForClose();
    }
  }
  subscribe<T extends keyof Topics>(
    topic: T,
    onEvent: (rev: string, payload: Topics[T]) => void,
    onResync: () => void,
    // Also refresh on the initial ACK. If registration fails, wait for a successful retry.
    { resyncOnSubscribe, onFirstAck }: { resyncOnSubscribe?: boolean; onFirstAck?: () => void } = {},
  ): () => void {
    const key = this.nextSubKey++;
    this.subs.set(key, { topic, onEvent: onEvent as Sub["onEvent"], onResync, resyncOnSubscribe, onFirstAck });
    if (this.welcomed) this.sendSubscribe(key, true);
    return () => {
      const sub = this.subs.get(key);
      if (!sub) return;
      if (sub.retryTimer !== undefined) clearTimeout(sub.retryTimer);
      sub.retryTimer = undefined;
      this.subs.delete(key);
      if (sub.subId !== undefined) {
        this.bySubId.delete(sub.subId);
        this.send({ type: "unsubscribe", subId: sub.subId });
      }
      // Keep pending subscription metadata to clean up a late acknowledgement.
      this.finishRegistration();
    };
  }
  private allocateId(): number {
    while (this.pending.has(this.nextId)) this.nextId = this.nextId === 0xffffffff ? 1 : this.nextId + 1;
    const id = this.nextId;
    this.nextId = id === 0xffffffff ? 1 : id + 1;
    return id;
  }
  private sendSubscribe(key: number, firstRegistration = false): void {
    const sub = this.subs.get(key);
    if (!sub || !this.welcomed || sub.subId !== undefined) return;
    if (sub.retryTimer !== undefined) {
      clearTimeout(sub.retryTimer);
      sub.retryTimer = undefined;
    }
    for (const p of this.pending.values()) if (p.subKey === key) return;
    const id = this.allocateId();
    this.pending.set(id, { resolve: () => {}, reject: () => {}, subKey: key, firstRegistration });
    this.send({ type: "subscribe", id, topic: sub.topic });
  }
  private scheduleSubscribeRetry(key: number): void {
    const sub = this.subs.get(key);
    if (!sub || !this.welcomed || sub.subId !== undefined || sub.retryTimer !== undefined) return;
    const attempt = sub.retryAttempt ?? 0;
    sub.retryAttempt = attempt + 1;
    sub.failed = true;
    const delay = Math.min(200 * 2 ** Math.min(attempt, 5), 5000);
    sub.retryTimer = setTimeout(() => {
      sub.retryTimer = undefined;
      if (this.running && this.welcomed) this.sendSubscribe(key);
    }, delay);
  }
  private send(msg: unknown): void {
    try {
      this.sendRaw(jsonFrame(msg));
    } catch {
      this.failConnection();
    }
  }
  private sendRaw(frame: Uint8Array, input?: InputWrites): boolean {
    if (!this.running || !this.live) return false;
    try {
      if (input) this.transport.send(frame, input);
      else this.transport.send(frame);
      return true;
    } catch {
      this.failConnection();
      return false;
    }
  }
  private setFailedAttempts(failed: number): void {
    if (this.failedAttempts === failed) return;
    this.failedAttempts = failed;
    for (const cb of this.attemptCbs) notify(() => cb(failed));
  }
  private setState(s: ClientState): void {
    if (this.state === s) return;
    if (s === "ready") this.timings.ready();
    this.state = s;
    for (const cb of this.stateCbs) notify(() => cb(s));
  }
  private take(id: number, outcome: Outcome): Pending | undefined {
    const p = this.pending.get(id);
    this.pending.delete(id);
    if (p?.started !== undefined) this.timings.finish(p.started, outcome);
    p?.cleanup?.();
    return p;
  }
  private onClosed(): void {
    if (this.running && this.state === "ready") this.timings.disconnected();
    // Only an open attempt can fail; a stop, and the close a failure itself causes, are not attempts.
    if (this.running && this.live && !this.welcomed) this.setFailedAttempts(this.failedAttempts + 1);
    this.connectionEpoch++;
    this.clearWelcomeTimer();
    this.live = false;
    this.welcomed = false;
    this.restoring = false;
    this.streams.reset();
    for (const id of this.pending.keys()) this.take(id, "failure")?.reject(new RpcError("connection_lost"));
    this.bySubId.clear();
    for (const sub of this.subs.values()) {
      sub.subId = undefined;
      if (sub.retryTimer !== undefined) clearTimeout(sub.retryTimer);
      sub.retryTimer = undefined;
      sub.retryAttempt = 0;
      sub.failed = false;
      sub.rejected = false;
    }
    if (this.state !== "versionMismatch") this.setState(this.everReady ? "reconnecting" : "connecting");
  }
  private clearWelcomeTimer(): void {
    if (this.welcomeTimer !== undefined) clearTimeout(this.welcomeTimer);
    this.welcomeTimer = undefined;
  }
  private failConnection(): void {
    if (!this.running) return;
    this.onClosed();
    if (this.transport.reconnect) {
      this.transport.reconnect();
      return;
    }
    this.transport.close();
    if (this.retryTimer !== undefined) return;
    this.retryTimer = setTimeout(
      () => {
        this.retryTimer = undefined;
        if (!this.running) return;
        try {
          this.transport.connect();
        } catch {
          this.failConnection();
        }
      },
      Math.min(200 * 2 ** Math.min(this.retryAttempt++, 5), 5000),
    );
  }
  private finishRegistration(): void {
    if (!this.welcomed || this.registering || this.state === "ready") return;
    for (const p of this.pending.values()) if (p.subKey !== undefined && this.subs.has(p.subKey)) return;
    // Snapshot the barrier participants before ready listeners can add new subscriptions.
    const refresh = [...this.subs].filter(([, sub]) =>
      sub.resyncOnSubscribe ? sub.subId !== undefined : this.restoring,
    );
    this.restoring = false;
    this.everReady = true;
    this.retryAttempt = 0;
    this.setState("ready");
    for (const [key, sub] of refresh) {
      if (this.welcomed && this.subs.has(key)) notify(sub.onResync);
    }
  }
  private onFrame(raw: Uint8Array): void {
    if (!this.running || !this.live) return;
    let msg: ServerMessage;
    try {
      const { kind } = validateFrame(raw);
      if (kind === FRAME.stream) {
        if (!this.welcomed) throw new Error("Stream before Welcome");
        // Stream handlers can retain bytes after this callback. JSON parsing is synchronous.
        this.streams.receive(raw.slice(FRAME_HEADER_BYTES));
        return;
      }
      if (kind !== FRAME.json) return;
      msg = parseServerMessage(raw.subarray(FRAME_HEADER_BYTES));
      if ((msg.type === "welcome") === this.welcomed) throw new Error("Unexpected handshake state");
    } catch {
      this.failConnection();
      return;
    }
    this.receive(msg);
  }
  private receive(msg: ServerMessage): void {
    switch (msg.type) {
      case "welcome": {
        this.clearWelcomeTimer();
        this.daemonVersion = msg.version;
        if (msg.protocol !== 1 || msg.version !== this.opts.version) {
          this.setState("versionMismatch");
          this.stop();
          return;
        }
        this.setFailedAttempts(0);
        this.welcomeCount += 1;
        for (const cb of this.welcomeCbs) notify(() => cb(this.welcomeCount));
        const changed = this.daemonId !== undefined && this.daemonId !== msg.daemonId;
        this.daemonId = msg.daemonId;
        this.supportsLookup = msg.supportsLookup === true;
        this.welcomed = true;
        this.restoring = this.everReady;
        this.registering = true;
        if (changed) for (const cb of this.resetCbs) notify(cb);
        for (const key of this.subs.keys()) this.sendSubscribe(key);
        this.registering = false;
        this.finishRegistration();
        return;
      }
      case "response": {
        const p = this.pending.get(msg.id);
        if (!p) return;
        if (p.subKey !== undefined && !msg.error) {
          this.failConnection();
          return;
        }
        this.take(msg.id, !msg.error ? "success" : msg.error.code === "cancelled" ? "cancelled" : "failure");
        if (msg.error) {
          p.reject(new RpcError(msg.error.code, msg.error.detail, msg.diagnosticId));
          if (p.subKey !== undefined) {
            const sub = this.subs.get(p.subKey);
            if (sub && PERMANENT_SUBSCRIBE_ERRORS.has(msg.error.code)) sub.rejected = true;
            else this.scheduleSubscribeRetry(p.subKey);
          }
        } else p.resolve(msg.result);
        this.finishRegistration();
        return;
      }
      case "subscribed": {
        const p = this.pending.get(msg.id);
        if (!p || p.subKey === undefined || this.bySubId.has(msg.subId)) {
          this.failConnection();
          return;
        }
        this.take(msg.id, "success");
        const sub = this.subs.get(p.subKey);
        if (sub) {
          if (sub.retryTimer !== undefined) {
            clearTimeout(sub.retryTimer);
            sub.retryTimer = undefined;
          }
          const recovered = sub.failed === true;
          sub.retryAttempt = 0;
          sub.failed = false;
          sub.subId = msg.subId;
          this.bySubId.set(msg.subId, p.subKey);
          // A retry or restored channel cannot validate reads sent behind
          // the initial registration. Both use the ordinary resync.
          if (!this.restoring && this.welcomed && (sub.resyncOnSubscribe ? this.state === "ready" : recovered))
            notify(p.firstRegistration && sub.onFirstAck ? sub.onFirstAck : sub.onResync);
        } else this.send({ type: "unsubscribe", subId: msg.subId });
        this.finishRegistration();
        return;
      }
      case "event": {
        const key = this.bySubId.get(msg.subId);
        if (key !== undefined) notify(() => this.subs.get(key)?.onEvent(msg.rev, msg.payload));
        return;
      }
      case "resync": {
        const key = this.bySubId.get(msg.subId);
        if (key !== undefined) notify(() => this.subs.get(key)?.onResync());
      }
    }
  }
}
