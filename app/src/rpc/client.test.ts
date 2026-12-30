import fixtures from "../../../crates/protocol/fixtures/envelopes.json";
import { RpcClient, type Transport, type TransportState } from "./client";
import { decodeFrame, encodeFrame, jsonFrame, streamFrame } from "./frame";

class FakeTransport implements Transport {
  sent: Record<string, unknown>[] = [];
  frames = new Set<(f: Uint8Array) => void>();
  states = new Set<(s: TransportState) => void>();
  connect = vi.fn(() => this.emit("open"));
  close = vi.fn(() => this.emit("closed"));
  reconnect = vi.fn(() => this.close());
  failSend = false;
  send(f: Uint8Array) {
    if (this.failSend) throw Error("send failed");
    this.sent.push(JSON.parse(new TextDecoder().decode(decodeFrame(f).body)));
  }
  onFrame(cb: (f: Uint8Array) => void) {
    this.frames.add(cb);
    return () => {
      this.frames.delete(cb);
    };
  }
  onState(cb: (s: TransportState) => void) {
    this.states.add(cb);
    return () => {
      this.states.delete(cb);
    };
  }
  emit(s: TransportState) {
    for (const cb of this.states) cb(s);
  }
  raw(f: Uint8Array) {
    for (const cb of this.frames) cb(f);
  }
  deliver(msg: unknown) {
    this.raw(jsonFrame(msg));
  }
  welcome(daemonId = "d-1") {
    this.deliver({ ...fixtures.server.welcome, daemonId });
  }
  last() {
    return this.sent.at(-1)!;
  }
}
function setup(ready = true) {
  const t = new FakeTransport();
  const c = new RpcClient(t, { version: "1.0.0-dev", instance: "test", client: "test" });
  c.start();
  if (ready) t.welcome();
  return { t, c };
}
describe("local diagnostics", () => {
  let now: number;
  beforeEach(() => {
    now = 1;
    vi.spyOn(performance, "now").mockImplementation(() => now);
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  test("out-of-order responses count once without exposing parameters, error details or the diagnostic probe", async () => {
    const { t, c } = setup();
    const secret = "/private/owned-value";
    const first = c.call("projects.add", { path: secret });
    const id = t.last().id;
    now += 7;
    const next = c.call("system.ping", {});
    now += 5;
    t.deliver({ type: "response", id: t.last().id, result: {} });
    t.deliver({ type: "response", id, result: { secret } });
    t.deliver({ type: "response", id, result: null });
    await Promise.all([first, next]);
    const probe = c.call("system.performance", {});
    now += 500;
    t.deliver({ type: "response", id: t.last().id, result: {} });
    await probe;
    for (const code of ["cancelled", "internal"]) {
      const bad = c.call("projects.add", { path: secret });
      t.deliver({ type: "response", id: t.last().id, error: { code, detail: secret }, diagnosticId: secret });
      await expect(bad).rejects.toMatchObject({ code });
    }
    expect(c.diagnostics().rpc).toEqual({ succeeded: 2, samples: 2, p50Ms: 5, p95Ms: 12, failed: 1, cancelled: 1 });
    expect(JSON.stringify(c.diagnostics())).not.toContain(secret);
    c.stop();
  });

  test("nearest-rank latency uses only the most recent 256 successful calls", async () => {
    const { t, c } = setup();
    expect(c.diagnostics().rpc).toMatchObject({ samples: 0, p50Ms: null, p95Ms: null });
    for (let i = -30; i < 256; i++) {
      const p = c.call("system.ping", {});
      now += i < 0 ? 5000 : i + 1;
      t.deliver({ type: "response", id: t.last().id, result: null });
      await p;
    }
    expect(c.diagnostics().rpc).toMatchObject({ succeeded: 286, samples: 256, p50Ms: 128, p95Ms: 244 });
    c.stop();
  });

  test("only a lost ready connection counts, with recovery measured through subscription acknowledgement", async () => {
    const { t, c } = setup(false);
    t.emit("closed");
    t.emit("open");
    const off = c.subscribe("projects.changed", vi.fn(), vi.fn());
    t.welcome();
    now = 20;
    expect(c.diagnostics().subscriptions).toEqual({ requested: 1, active: 0, waiting: 1, rejected: 0 });
    t.deliver({ type: "subscribed", id: t.last().id, subId: 7, rev: "1" });
    const pending = c.call("system.ping", {});
    now = 50;
    t.emit("closed");
    t.emit("closed");
    await expect(pending).rejects.toMatchObject({ code: "connection_lost" });
    t.emit("open");
    t.welcome("new");
    now = 175;
    expect(c.diagnostics().connection).toMatchObject({ firstReadyMs: 20, disconnects: 1, reconnects: 0 });
    t.deliver({ type: "subscribed", id: t.last().id, subId: 8, rev: "1" });
    expect(c.diagnostics().connection).toMatchObject({
      firstReadyMs: 20,
      disconnects: 1,
      reconnects: 1,
      lastRecoveryMs: 125,
    });
    expect(c.diagnostics().rpc.failed).toBe(1);
    const denied = c.subscribe("projects.changed", vi.fn(), vi.fn());
    t.deliver({ type: "response", id: t.last().id, error: { code: "not_found" } });
    expect(c.diagnostics().subscriptions).toEqual({ requested: 2, active: 1, waiting: 0, rejected: 1 });
    denied();
    off();
    expect(c.diagnostics().subscriptions).toEqual({ requested: 0, active: 0, waiting: 0, rejected: 0 });
    c.stop();
    c.start();
    t.welcome();
    expect(c.diagnostics().connection).toMatchObject({ disconnects: 1, reconnects: 1 });
    c.stop();
  });
});

test("start/stop are idempotent and can restart without duplicate listeners", async () => {
  const { t, c } = setup();
  c.start();
  expect(t.connect).toHaveBeenCalledTimes(1);
  expect(t.sent[0]).toMatchObject({ type: "hello", protocol: 1, supportsLookup: true });
  const p = c.call("system.ping", {});
  c.stop();
  c.stop();
  await expect(p).rejects.toMatchObject({ code: "connection_lost" });
  expect(t.frames.size).toBe(0);
  c.start();
  t.welcome();
  expect(c.state).toBe("ready");
  expect(t.frames.size).toBe(1);
});
test("results, null and typed errors retain diagnostic detail", async () => {
  const { t, c } = setup();
  const p = c.call("system.ping", {});
  t.raw(Uint8Array.of(0, ...jsonFrame({ type: "response", id: t.last().id, result: null }), 0).subarray(1, -1));
  await expect(p).resolves.toBeNull();
  const bad = c.call("projects.add", { path: "rel" }, { clientRequestId: "stable" });
  expect(t.last().clientRequestId).toBe("stable");
  t.deliver({
    type: "response",
    id: t.last().id,
    error: { code: "projects.path_invalid", detail: { path: "rel" } },
    diagnosticId: "diag",
  });
  await expect(bad).rejects.toMatchObject({
    code: "projects.path_invalid",
    detail: { path: "rel" },
    diagnosticId: "diag",
  });
});
test("reconnect rejects calls, resubscribes, resyncs and resets only on daemon change", async () => {
  const { t, c } = setup();
  const event = vi.fn(),
    resync = vi.fn(),
    reset = vi.fn();
  c.onReset(reset);
  c.subscribe("projects.changed", event, resync);
  t.deliver({ type: "subscribed", id: t.last().id, subId: 7, rev: "1" });
  t.deliver({ type: "event", subId: 7, rev: "2", payload: { rev: "2" } });
  expect(event).toHaveBeenCalledWith("2", { rev: "2" });
  t.deliver({ type: "resync", subId: 7 });
  expect(resync).toHaveBeenCalledTimes(1);
  const p = c.call("projects.list", {});
  t.emit("closed");
  await expect(p).rejects.toMatchObject({ code: "connection_lost" });
  expect(c.state).toBe("reconnecting");
  t.emit("open");
  t.welcome();
  expect(t.last()).toMatchObject({ type: "subscribe", topic: "projects.changed" });
  expect(resync).toHaveBeenCalledTimes(1);
  expect(c.state).toBe("reconnecting");
  t.deliver({ type: "subscribed", id: t.last().id, subId: 8, rev: "2" });
  expect(c.state).toBe("ready");
  expect(resync).toHaveBeenCalledTimes(2);
  expect(reset).not.toHaveBeenCalled();
  t.emit("closed");
  t.emit("open");
  t.welcome("d-2");
  expect(reset).toHaveBeenCalledTimes(1);
});
test.each([{ version: "old" }, { protocol: 2 }])("mismatch closes and stays terminal: %j", (override) => {
  const { t, c } = setup(false);
  t.deliver({ ...fixtures.server.welcome, ...override });
  expect(c.state).toBe("versionMismatch");
  expect(t.close).toHaveBeenCalledOnce();
  t.emit("open");
  expect(t.sent).toHaveLength(1);
});
test("late subscription acknowledgement is unsubscribed after local disposal", () => {
  const { t, c } = setup();
  const off = c.subscribe("projects.changed", vi.fn(), vi.fn());
  const id = t.last().id;
  off();
  off();
  t.deliver({ type: "subscribed", id, subId: 42, rev: "1" });
  expect(t.last()).toEqual({ type: "unsubscribe", subId: 42 });
});
test("abort before send rejects; in-flight cancel waits for authoritative mutation outcome", async () => {
  const { t, c } = setup();
  const a = new AbortController();
  a.abort();
  await expect(c.call("projects.add", { path: "/p" }, { signal: a.signal })).rejects.toMatchObject({
    code: "cancelled",
  });
  expect(t.sent).toHaveLength(1);
  const b = new AbortController();
  const remove = vi.spyOn(b.signal, "removeEventListener");
  const p = c.call("projects.add", { path: "/p" }, { signal: b.signal });
  const id = t.last().id;
  b.abort();
  expect(t.last()).toEqual({ type: "cancel", id });
  t.deliver({ type: "response", id, result: { id: "created" } });
  await expect(p).resolves.toEqual({ id: "created" });
  expect(remove).toHaveBeenCalled();
  const d = new AbortController();
  const q = c.call("system.ping", {}, { signal: d.signal });
  t.deliver({ type: "response", id: t.last().id, error: { code: "cancelled" } });
  await expect(q).rejects.toMatchObject({ code: "cancelled" });
  const count = t.sent.length;
  d.abort();
  expect(t.sent).toHaveLength(count);
});
test("send failure settles pending calls and closes cleanly", async () => {
  const { t, c } = setup();
  const p = c.call("system.ping", {});
  t.failSend = true;
  const q = c.call("system.ping", {});
  await expect(q).rejects.toMatchObject({ code: "connection_lost" });
  await expect(p).rejects.toMatchObject({ code: "connection_lost" });
  expect(t.close).toHaveBeenCalled();
});
test.each([
  null,
  {},
  { type: "unknown" },
  { type: "response", id: 1 },
  { type: "response", id: -1, result: 1 },
  { type: "response", id: 1, result: 1, error: { code: "internal" } },
  { type: "event", subId: 1, rev: 2, payload: {} },
  { type: "welcome", protocol: 1 },
  { ...fixtures.server.welcome },
])("bad envelopes fail the live connection: %j", async (msg) => {
  const { t, c } = setup();
  const p = c.call("system.ping", {});
  expect(() => t.deliver(msg)).not.toThrow();
  await expect(p).rejects.toMatchObject({ code: "connection_lost" });
  expect(t.close).toHaveBeenCalled();
});
test.each([new Uint8Array([255]), new TextEncoder().encode("{")])(
  "bad UTF8/JSON rejects pending without escaping callback",
  async (body) => {
    const { t, c } = setup();
    const p = c.call("system.ping", {});
    expect(() => t.raw(encodeFrame({ kind: 0, channel: 0, body }))).not.toThrow();
    await expect(p).rejects.toMatchObject({ code: "connection_lost" });
  },
);
test("welcome before open is ignored and response before welcome is rejected", () => {
  const { t, c } = setup(false);
  t.emit("closed");
  t.welcome();
  expect(c.state).not.toBe("ready");
  t.emit("open");
  t.deliver({ type: "response", id: 1, result: 1 });
  expect(t.close).toHaveBeenCalled();
});

test("initial registration and restoration wait for all live subscriptions; disposal and rejection drain barrier", () => {
  const { t, c } = setup(false);
  const resync = vi.fn();
  const off = c.subscribe("projects.changed", vi.fn(), resync);
  c.subscribe("projects.changed", vi.fn(), resync);
  t.welcome();
  expect(c.state).toBe("connecting");
  const first = t.sent.at(-2)!.id,
    second = t.last().id;
  t.deliver({ type: "subscribed", id: first, subId: 1, rev: "1" });
  expect(c.state).toBe("connecting");
  t.deliver({ type: "subscribed", id: second, subId: 2, rev: "1" });
  expect(c.state).toBe("ready");
  t.emit("closed");
  t.emit("open");
  t.welcome();
  const late = t.sent.at(-2)!.id,
    rejected = t.last().id;
  off();
  expect(c.state).toBe("reconnecting");
  t.deliver({ type: "response", id: rejected, error: { code: "not_found" } });
  expect(c.state).toBe("ready");
  expect(resync).toHaveBeenCalledTimes(1);
  t.deliver({ type: "subscribed", id: late, subId: 3, rev: "1" });
  expect(t.last()).toEqual({ type: "unsubscribe", subId: 3 });
  expect(resync).toHaveBeenCalledTimes(1);
});
test("request IDs wrap within u32 and skip pending IDs", async () => {
  const { t, c } = setup();
  const first = c.call("system.ping", {});
  const firstId = t.last().id;
  Object.assign(c, { nextId: 0xffffffff });
  const last = c.call("system.ping", {});
  expect(t.last().id).toBe(0xffffffff);
  const wrapped = c.call("system.ping", {});
  expect(t.last().id).toBe(2);
  for (const id of [firstId, 0xffffffff, 2]) t.deliver({ type: "response", id, result: null });
  await Promise.all([first, last, wrapped]);
});

test("transient send failure allows transport recovery without restarting client", async () => {
  const { t, c } = setup();
  t.failSend = true;
  const p = c.call("system.ping", {});
  await expect(p).rejects.toMatchObject({ code: "connection_lost" });
  t.failSend = false;
  t.emit("open");
  t.welcome();
  expect(c.state).toBe("ready");
  expect(t.frames.size).toBe(1);
});
test.each(["bad", "-1", "1.5", ""])("malformed revision %s cannot escape through a consumer", (rev) => {
  const { t, c } = setup();
  const event = vi.fn();
  c.subscribe("projects.changed", event, vi.fn());
  t.deliver({ type: "subscribed", id: t.last().id, subId: 1, rev: "1" });
  expect(() => t.deliver({ type: "event", subId: 1, rev, payload: {} })).not.toThrow();
  expect(event).not.toHaveBeenCalled();
  expect(t.close).toHaveBeenCalled();
});
test("throwing reset listeners do not interrupt restoration or other listeners", () => {
  const { t, c } = setup();
  const log = vi.spyOn(console, "error").mockImplementation(() => {});
  const reset = vi.fn();
  c.onReset(() => {
    throw Error("consumer failed");
  });
  c.onReset(reset);
  t.emit("closed");
  t.emit("open");
  expect(() => t.welcome("d-2")).not.toThrow();
  expect(c.state).toBe("ready");
  expect(reset).toHaveBeenCalledOnce();
  log.mockRestore();
});
test("fallback reconnect is delayed, bounded, and stop cancels its timer", async () => {
  vi.useFakeTimers();
  try {
    const { t, c } = setup();
    Object.assign(t, { reconnect: undefined });
    t.failSend = true;
    const p = c.call("system.ping", {});
    await expect(p).rejects.toMatchObject({ code: "connection_lost" });
    for (const delay of [200, 400, 800, 1600, 3200, 5000, 5000]) {
      const count = t.connect.mock.calls.length;
      vi.advanceTimersByTime(delay - 1);
      expect(t.connect).toHaveBeenCalledTimes(count);
      vi.advanceTimersByTime(1);
      expect(t.connect).toHaveBeenCalledTimes(count + 1);
    }
    c.stop();
    const count = t.connect.mock.calls.length;
    vi.runAllTimers();
    expect(t.connect).toHaveBeenCalledTimes(count);
    expect(t.frames.size).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});
test("a subscription created by reset listener is registered once", () => {
  const { t, c } = setup();
  c.onReset(() => c.subscribe("projects.changed", vi.fn(), vi.fn()));
  t.emit("closed");
  t.emit("open");
  t.welcome("d-2");
  expect(t.sent.filter((m) => m.type === "subscribe")).toHaveLength(1);
  expect(c.state).toBe("reconnecting");
  t.deliver({ type: "subscribed", id: t.last().id, subId: 1, rev: "1" });
  expect(c.state).toBe("ready");
});

describe("Welcome deadline", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  test("silent open connection retries after a bounded wait and fallback backoff", () => {
    const { t, c } = setup(false);
    Object.assign(t, { reconnect: undefined });
    vi.advanceTimersByTime(4999);
    expect(t.close).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(t.close).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(199);
    expect(t.connect).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(1);
    expect(t.connect).toHaveBeenCalledTimes(2);
    t.welcome();
    expect(c.state).toBe("ready");
    expect(vi.getTimerCount()).toBe(0);
    c.stop();
  });

  test("timeout delegates to transport reconnect and ignores its stale callback", () => {
    const timer = vi.spyOn(globalThis, "setTimeout");
    const { t, c } = setup(false);
    const stale = timer.mock.calls.at(-1)![0] as () => void;
    vi.advanceTimersByTime(5000);
    expect(t.reconnect).toHaveBeenCalledOnce();
    t.emit("open");
    stale();
    expect(t.reconnect).toHaveBeenCalledOnce();
    t.welcome();
    expect(c.state).toBe("ready");
    expect(vi.getTimerCount()).toBe(0);
    c.stop();
    timer.mockRestore();
  });

  test.each(["welcome", "closed", "stop", "mismatch"])("%s cancels the deadline", (event) => {
    const { t, c } = setup(false);
    expect(vi.getTimerCount()).toBe(1);
    if (event === "welcome") t.welcome();
    if (event === "closed") t.emit("closed");
    if (event === "stop") c.stop();
    if (event === "mismatch") t.deliver({ ...fixtures.server.welcome, version: "old" });
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(5000);
    expect(t.reconnect).not.toHaveBeenCalled();
    c.stop();
  });

  test("attempts that time out or close before Welcome are counted until the next Welcome", () => {
    const { t, c } = setup(false);
    const seen: number[] = [];
    c.onFailedAttempts((count) => seen.push(count));
    for (let attempt = 1; attempt <= 5; attempt++) {
      vi.advanceTimersByTime(5000);
      expect(c.failedAttempts).toBe(attempt);
      t.emit("open");
    }
    // The bridge dropping an open attempt counts too; the transport's own close after it does not.
    t.emit("closed");
    t.emit("closed");
    expect(c.failedAttempts).toBe(6);
    t.emit("open");
    t.welcome();
    expect(c.failedAttempts).toBe(0);
    expect(seen).toEqual([1, 2, 3, 4, 5, 6, 0]);
    c.stop();
  });

  test("a connection lost after Welcome and a stop are not failed attempts", () => {
    const { t, c } = setup();
    t.emit("closed");
    expect(c.state).toBe("reconnecting");
    t.emit("open");
    c.stop();
    expect(c.failedAttempts).toBe(0);
  });

  test("synchronous Welcome during Hello send leaves no timer", () => {
    const t = new FakeTransport();
    const send = t.send.bind(t);
    t.send = (frame) => {
      send(frame);
      t.welcome();
    };
    const c = new RpcClient(t, { version: "1.0.0-dev", instance: "test", client: "test" });
    c.start();
    expect(c.state).toBe("ready");
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(5000);
    expect(t.reconnect).not.toHaveBeenCalled();
    c.stop();
  });
});

test("throwing attach metadata handler disconnects a confirmed stream with no early data", async () => {
  const { t, c } = setup();
  const onData = vi.fn(),
    onEnd = vi.fn();
  const opening = c.openStream(
    "terminal.attach",
    { id: "t1", cols: 80, rows: 24, readOnly: true },
    {
      onData,
      onEnd,
      onOpened: () => {
        throw new Error("renderer grid failed");
      },
    },
  );
  t.deliver({ type: "response", id: t.last().id, result: { streamId: 7, cols: 132, rows: 43 } });
  await expect(opening).rejects.toThrow("renderer grid failed");
  expect(t.reconnect).toHaveBeenCalledOnce();
  expect(c.state).toBe("reconnecting");
  expect(onEnd).toHaveBeenCalledOnce();
  t.raw(streamFrame(7, 0, new Uint8Array([65])));
  expect(onData).not.toHaveBeenCalled();
  c.stop();
});
test("attach metadata callback stopping client never replays early data", async () => {
  const { t, c } = setup();
  const onData = vi.fn(),
    onEnd = vi.fn();
  const opening = c.openStream(
    "terminal.attach",
    { id: "t1", cols: 80, rows: 24, readOnly: true },
    {
      onData,
      onEnd,
      onOpened: () => c.stop(),
    },
  );
  t.raw(streamFrame(7, 0, new Uint8Array([27, 91, 72])));
  t.deliver({ type: "response", id: t.last().id, result: { streamId: 7, cols: 132, rows: 43 } });
  await expect(opening).rejects.toMatchObject({ code: "connection_lost" });
  expect(onData).not.toHaveBeenCalled();
  expect(onEnd).toHaveBeenCalledOnce();
});

test("transient subscribe error retries with backoff and triggers onResync upon recovery", () => {
  vi.useFakeTimers();
  try {
    const { t, c } = setup(false);
    const onEvent = vi.fn();
    const onResync = vi.fn();
    const off = c.subscribe("projects.changed", onEvent, onResync);
    t.welcome();
    const first = t.last().id;
    t.deliver({ type: "response", id: first, error: { code: "internal" } });
    expect(c.state).toBe("ready");
    vi.advanceTimersByTime(200);
    const retry = t.last();
    expect(retry.type).toBe("subscribe");
    expect(retry.id).not.toBe(first);
    t.deliver({ type: "subscribed", id: retry.id, subId: 9, rev: "1" });
    expect(onResync).toHaveBeenCalledTimes(1);
    t.deliver({ type: "event", subId: 9, rev: "2", payload: { rev: "2" } });
    expect(onEvent).toHaveBeenCalledWith("2", { rev: "2" });
    off();
    c.stop();
  } finally {
    vi.useRealTimers();
  }
});

test("permanent subscribe error does not retry and unsubscribe cancels pending transient retry", () => {
  vi.useFakeTimers();
  try {
    const { t, c } = setup(false);
    const offPerm = c.subscribe("projects.changed", vi.fn(), vi.fn());
    const offTrans = c.subscribe("agents.changed", vi.fn(), vi.fn());
    t.welcome();
    const permId = t.sent.at(-2)!.id;
    const transId = t.last().id;
    t.deliver({ type: "response", id: permId, error: { code: "method_not_found" } });
    t.deliver({ type: "response", id: transId, error: { code: "internal" } });
    const countAfter = t.sent.length;
    offTrans();
    vi.advanceTimersByTime(10_000);
    expect(t.sent).toHaveLength(countAfter);
    offPerm();
    c.stop();
  } finally {
    vi.useRealTimers();
  }
});
test("opted-in initial resync waits for the entire registration barrier", () => {
  const { t, c } = setup(false);
  const sync = vi.fn(() => c.state);
  c.subscribe("notify.raised", vi.fn(), sync, { resyncOnSubscribe: true });
  c.subscribe("projects.changed", vi.fn(), vi.fn());
  t.welcome();
  t.deliver({ type: "subscribed", id: t.sent.at(-2)!.id, subId: 1, rev: "1" });
  expect(sync).not.toHaveBeenCalled();
  t.deliver({ type: "subscribed", id: t.last().id, subId: 2, rev: "1" });
  expect(sync.mock.results.map((r) => r.value)).toEqual(["ready"]);
});
