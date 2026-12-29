import { act } from "@testing-library/react";
import { RpcClient } from "./client";
import { decodeFrame, encodeFrame, FRAME, jsonFrame, streamFrame } from "./frame";
import { tauriTransport } from "./transport-tauri";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invoke,
  Channel: class {
    onmessage = (_: ArrayBuffer) => {};
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((a, b) => {
    resolve = a;
    reject = b;
  });
  return { promise, resolve, reject };
}
const flush = () => act(async () => {});
const opened = (attachmentId: string) => ({ attachmentId, bridgeId: "1", channelId: 1, state: "open", revision: "1" });
beforeEach(() => {
  vi.useFakeTimers();
  mocks.invoke.mockReset();
  mocks.listen.mockReset();
  mocks.listen.mockResolvedValue(vi.fn());
  mocks.invoke.mockImplementation(async (cmd, args) => (cmd === "rpc_attach" ? opened(args.attachmentId) : undefined));
});
afterEach(() => vi.useRealTimers());
test("close while listen is pending never attaches and releases late listener", async () => {
  const wait = deferred<() => void>();
  const off = vi.fn();
  mocks.listen.mockReturnValue(wait.promise);
  const t = tauriTransport();
  t.connect();
  t.close();
  wait.resolve(off);
  await flush();
  expect(off).toHaveBeenCalledOnce();
  expect(mocks.invoke).not.toHaveBeenCalledWith("rpc_attach", expect.anything());
});
test("late attach is detached by its lease and cannot reopen a restarted transport", async () => {
  const wait = deferred<unknown>();
  mocks.invoke.mockImplementation((cmd) => (cmd === "rpc_attach" ? wait.promise : Promise.resolve()));
  const t = tauriTransport();
  const state = vi.fn();
  t.onState(state);
  t.connect();
  await flush();
  const old = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
  t.close();
  t.connect();
  await flush();
  wait.resolve(opened(old.attachmentId));
  await flush();
  expect(mocks.invoke).toHaveBeenCalledWith("rpc_detach", { attachmentId: old.attachmentId });
  expect(state).not.toHaveBeenCalledWith("open");
  t.close();
});
test("newer notice wins over attach snapshot and bridge reopen retains attachment", async () => {
  const wait = deferred<unknown>();
  mocks.invoke.mockImplementation((cmd) => (cmd === "rpc_attach" ? wait.promise : Promise.resolve()));
  const t = tauriTransport();
  const state = vi.fn();
  t.onState(state);
  t.connect();
  await flush();
  const args = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
  const notice = mocks.listen.mock.calls[0]?.[1];
  notice({ payload: { ...opened(args.attachmentId), state: "closed", revision: "10" } });
  wait.resolve({ ...opened(args.attachmentId), revision: "9" });
  await flush();
  expect(() => t.send(jsonFrame({}))).toThrow();
  notice({ payload: { attachmentId: args.attachmentId, bridgeId: "11", channelId: 2, state: "open", revision: "11" } });
  t.send(jsonFrame({}));
  await flush();
  expect(mocks.invoke).toHaveBeenCalledWith("rpc_send", expect.any(Uint8Array), {
    headers: { "x-devbox-attachment": args.attachmentId, "x-devbox-bridge": "11" },
  });
  t.close();
});
test.each([
  { bridgeId: undefined },
  { bridgeId: 3 },
  { bridgeId: "0" },
  { bridgeId: "bad" },
  { channelId: undefined },
  { channelId: 0 },
  { channelId: 1.5 },
  { channelId: 0x100000000 },
])("an invalid open route %j never authorizes writes", async (invalid) => {
  mocks.invoke.mockImplementation(async (cmd, args) =>
    cmd === "rpc_attach" ? { ...opened(args.attachmentId), ...invalid } : undefined,
  );
  const t = tauriTransport();
  t.connect();
  await flush();
  expect(() => t.send(jsonFrame({}))).toThrow("not open");
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "rpc_send")).toBe(false);
  t.close();
});
test("the channel of an open attachment cannot change within a single bridge", async () => {
  const t = tauriTransport();
  t.connect();
  await flush();
  const { attachmentId } = mocks.invoke.mock.calls.find(([cmd]) => cmd === "rpc_attach")![1];
  mocks.listen.mock.calls[0]![1]({ payload: { ...opened(attachmentId), channelId: 2, revision: "2" } });
  expect(() => t.send(jsonFrame({}))).toThrow("not open");
  t.close();
});
test("serialized writes fail closed, discard queued frames and retry own attachment", async () => {
  const wait = deferred<void>();
  mocks.invoke.mockImplementation((cmd, args) =>
    cmd === "rpc_attach"
      ? Promise.resolve(opened(args.attachmentId))
      : cmd === "rpc_send"
        ? wait.promise
        : Promise.resolve(),
  );
  const t = tauriTransport();
  const state = vi.fn();
  t.onState(state);
  t.connect();
  await flush();
  t.send(jsonFrame({ a: 1 }));
  t.send(jsonFrame({ a: 2 }));
  await flush();
  expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_send")).toHaveLength(1);
  wait.reject({ kind: "bridgeClosed" });
  await flush();
  expect(state).toHaveBeenLastCalledWith("closed");
  expect(() => t.send(jsonFrame({}))).toThrow();
  await vi.advanceTimersByTimeAsync(200);
  expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_attach")).toHaveLength(2);
  expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_send")).toHaveLength(1);
  t.close();
});
test("listener failure retries, but explicit close cancels scheduled retries", async () => {
  mocks.listen.mockRejectedValueOnce({ kind: "unavailable" });
  const t = tauriTransport();
  const state = vi.fn();
  t.onState(state);
  t.connect();
  await flush();
  expect(state).toHaveBeenLastCalledWith("closed");
  await vi.advanceTimersByTimeAsync(200);
  expect(state).toHaveBeenLastCalledWith("open");
  t.reconnect?.();
  t.close();
  await vi.advanceTimersByTimeAsync(10000);
  expect(mocks.listen).toHaveBeenCalledTimes(2);
});
test("old channel and failed write cannot affect a new attachment", async () => {
  const wait = deferred<void>();
  mocks.invoke.mockImplementation((cmd, args) =>
    cmd === "rpc_attach"
      ? Promise.resolve(opened(args.attachmentId))
      : cmd === "rpc_send"
        ? wait.promise
        : Promise.resolve(),
  );
  const t = tauriTransport();
  const frame = vi.fn();
  const state = vi.fn();
  t.onFrame(frame);
  t.onState(state);
  t.connect();
  await flush();
  const old = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
  t.send(jsonFrame({}));
  t.close();
  t.connect();
  await flush();
  old.onFrame.onmessage(fromNative(jsonFrame({ stale: true }), 1));
  wait.reject({ kind: "closed" });
  await flush();
  expect(frame).not.toHaveBeenCalled();
  expect(state).toHaveBeenLastCalledWith("open");
  t.close();
});
test("malformed incoming frames close the connection and pending writes are bounded", async () => {
  const t = tauriTransport();
  const state = vi.fn();
  t.onState(state);
  t.connect();
  await flush();
  const args = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
  args.onFrame.onmessage(new ArrayBuffer(2));
  expect(state).toHaveBeenLastCalledWith("closed");
  await vi.advanceTimersByTimeAsync(200);
  mocks.invoke.mockImplementation((cmd) => (cmd === "rpc_send" ? new Promise(() => {}) : Promise.resolve()));
  for (let i = 0; i < 256; i++) t.send(jsonFrame({ i }));
  expect(() => t.send(jsonFrame({}))).toThrow("queue is full");
  expect(state).toHaveBeenLastCalledWith("closed");
  t.close();
});
test("reopening the SAME attachment starts a fresh sender and ignores stale failure", async () => {
  const oldSend = deferred<void>();
  mocks.invoke.mockImplementation((cmd, args) =>
    cmd === "rpc_attach" ? Promise.resolve(opened(args.attachmentId)) : Promise.resolve(),
  );
  const t = tauriTransport();
  const states = vi.fn();
  t.onState(states);
  t.connect();
  await flush();
  const args = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
  const notice = mocks.listen.mock.calls[0]?.[1];
  mocks.invoke.mockImplementation((cmd) => (cmd === "rpc_send" ? oldSend.promise : Promise.resolve()));
  t.send(jsonFrame({ old: 1 }));
  t.send(jsonFrame({ type: "streamCredit", stream: 9, bytes: 1 }, FRAME.control));
  t.send(jsonFrame({ type: "streamCredit", stream: 9, bytes: 2 }, FRAME.control));
  notice({ payload: { attachmentId: args.attachmentId, bridgeId: "1", channelId: 1, state: "closed", revision: "2" } });
  notice({ payload: { attachmentId: args.attachmentId, bridgeId: "3", channelId: 2, state: "open", revision: "3" } });
  mocks.invoke.mockImplementation(() => Promise.resolve());
  const fresh = jsonFrame({ new: 1 });
  t.send(fresh);
  await flush();
  expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_send")).toHaveLength(2);
  oldSend.reject(new Error("stale epoch"));
  await flush();
  expect(states).toHaveBeenLastCalledWith("open");
  expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_attach")).toHaveLength(1);
  t.send(jsonFrame({ new: 2 }));
  await flush();
  expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_send")).toHaveLength(3);
  t.close();
});
test("a new bridge opens before the old close notice and starts with Hello instead of pending calls", async () => {
  const first = { bridgeId: "7", channelId: 9, state: "open", revision: "9" };
  mocks.invoke.mockImplementation(async (cmd, args) =>
    cmd === "rpc_attach" ? { attachmentId: args.attachmentId, ...first } : undefined,
  );
  const client = new RpcClient(tauriTransport(), { version: "v", instance: "test", client: "test" });
  client.start();
  await flush();
  const { attachmentId, onFrame } = mocks.invoke.mock.calls.find(([cmd]) => cmd === "rpc_attach")![1];
  const notice = mocks.listen.mock.calls[0]![1];
  const welcome = (id: number) =>
    onFrame.onmessage(fromNative(jsonFrame({ type: "welcome", version: "v", protocol: 1, daemonId: "d" }), id));
  welcome(9);
  const stalled = deferred<void>();
  mocks.invoke.mockReturnValueOnce(stalled.promise);
  const ping = () => client.call("system.ping", {}).catch((error) => error.code);
  const pending = [ping(), ping()];
  // A second window attached. Keep the first sender and its queue.
  notice({ payload: { attachmentId, bridgeId: "7", channelId: 9, state: "open", revision: "10" } });
  expect(client.state).toBe("ready");
  notice({ payload: { attachmentId, bridgeId: "12", channelId: 10, state: "open", revision: "13" } });
  notice({ payload: { attachmentId, bridgeId: "7", channelId: 9, state: "closed", revision: "11" } });
  expect(client.state).toBe("reconnecting");
  welcome(10);
  stalled.reject(new Error("expired bridge"));
  await flush();
  expect(client.state).toBe("ready");
  expect(await Promise.all(pending)).toEqual(["connection_lost", "connection_lost"]);
  const sent = mocks.invoke.mock.calls
    .filter(([cmd]) => cmd === "rpc_send")
    .map(([, frame, { headers }]) => [
      JSON.parse(new TextDecoder().decode(decodeFrame(frame).body)).type,
      headers["x-devbox-attachment"],
      headers["x-devbox-bridge"],
    ]);
  expect(sent).toEqual([
    ["hello", attachmentId, "7"],
    ["request", attachmentId, "7"],
    ["hello", attachmentId, "12"],
  ]);
  client.stop();
});
function fromNative(frame: Uint8Array, channelId: number) {
  new DataView(frame.buffer, frame.byteOffset, frame.byteLength).setUint32(5, channelId, true);
  return frame.buffer;
}
test("old frames on a retained Tauri channel cannot finish or break the replacement handshake", async () => {
  const first = { bridgeId: "7", channelId: 41, state: "open", revision: "9" };
  mocks.invoke.mockImplementation(async (cmd, args) =>
    cmd === "rpc_attach" ? { attachmentId: args.attachmentId, ...first } : undefined,
  );
  const t = tauriTransport();
  const received = vi.fn();
  t.onFrame(received);
  const client = new RpcClient(t, { version: "v", instance: "test", client: "test" });
  client.start();
  await flush();
  const { attachmentId, onFrame } = mocks.invoke.mock.calls.find(([cmd]) => cmd === "rpc_attach")![1];
  const notice = mocks.listen.mock.calls[0]![1];
  notice({ payload: { attachmentId, bridgeId: "12", channelId: 55, state: "open", revision: "13" } });
  const welcome = (channel: number, daemonId: string) =>
    onFrame.onmessage(fromNative(jsonFrame({ type: "welcome", version: "v", protocol: 1, daemonId }), channel));
  welcome(41, "stale");
  expect(client.welcomeCount).toBe(0);
  onFrame.onmessage(fromNative(streamFrame(1, 0, Uint8Array.of(9)), 41));
  welcome(55, "current");
  welcome(41, "stale");
  expect(client.state).toBe("ready");
  expect(client.daemonId).toBe("current");
  expect(received).toHaveBeenCalledOnce();
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "rpc_attach")).toHaveLength(1);
  client.stop();
});
const closedNotice = (attachmentId: string) => ({ ...opened(attachmentId), state: "closed", revision: "2" });
const reopened = (attachmentId: string) => ({
  attachmentId,
  bridgeId: "3",
  channelId: 2,
  state: "open",
  revision: "4",
});
test.each(["snapshot", "event"])(
  "a lost open after a closed %s recovers the idle lease without replay",
  async (how) => {
    let checks = 0;
    mocks.invoke.mockImplementation(async (cmd, { attachmentId }) => {
      if (cmd === "rpc_attach") return how === "snapshot" ? closedNotice(attachmentId) : opened(attachmentId);
      if (cmd === "rpc_status") return ++checks === 1 ? closedNotice(attachmentId) : reopened(attachmentId);
    });
    const client = new RpcClient(tauriTransport(), { version: "v", instance: "test", client: "test" });
    client.start();
    await flush();
    const { attachmentId, onFrame } = mocks.invoke.mock.calls.find(([cmd]) => cmd === "rpc_attach")![1];
    const welcome = (id: number) =>
      onFrame.onmessage(fromNative(jsonFrame({ type: "welcome", version: "v", protocol: 1, daemonId: "d" }), id));
    if (how === "event") {
      welcome(1);
      await vi.advanceTimersByTimeAsync(10_000);
      const ping = client.call("system.ping", {});
      mocks.listen.mock.calls[0]![1]({ payload: closedNotice(attachmentId) });
      await expect(ping).rejects.toMatchObject({ code: "connection_lost" });
    }
    await vi.advanceTimersByTimeAsync(1999);
    expect(checks).toBe(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(mocks.invoke).toHaveBeenCalledWith("rpc_status", { attachmentId });
    await vi.advanceTimersByTimeAsync(4999);
    expect(checks).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    welcome(2);
    expect(client.state).toBe("ready");
    await vi.advanceTimersByTimeAsync(20_000);
    expect(checks).toBe(2);
    expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "rpc_attach")).toHaveLength(1);
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "rpc_detach")).toBe(false);
    const sent = mocks.invoke.mock.calls
      .filter(([cmd]) => cmd === "rpc_send")
      .map(([, frame]) => JSON.parse(new TextDecoder().decode(decodeFrame(frame).body)).type);
    expect(sent).toEqual(how === "snapshot" ? ["hello"] : ["hello", "request", "hello"]);
    client.stop();
  },
);
test.each(["reply", "failure"])("a late status %s cannot close a bridge opened by an event", async (how) => {
  const pending = deferred<unknown>();
  mocks.invoke.mockImplementation(async (cmd, { attachmentId }) => {
    if (cmd === "rpc_attach") return closedNotice(attachmentId);
    if (cmd === "rpc_status") return pending.promise;
  });
  const t = tauriTransport();
  t.connect();
  await flush();
  const { attachmentId } = mocks.invoke.mock.calls.find(([cmd]) => cmd === "rpc_attach")![1];
  await vi.advanceTimersByTimeAsync(10_000);
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "rpc_status")).toHaveLength(1);
  mocks.listen.mock.calls[0]![1]({ payload: reopened(attachmentId) });
  if (how === "reply") pending.resolve({ ...closedNotice(attachmentId), revision: "5" });
  else pending.reject(new Error("expired lease"));
  await vi.advanceTimersByTimeAsync(10_000);
  t.send(jsonFrame({}));
  expect(mocks.invoke).toHaveBeenCalledWith("rpc_send", expect.any(Uint8Array), {
    headers: { "x-devbox-attachment": attachmentId, "x-devbox-bridge": "3" },
  });
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "rpc_status")).toHaveLength(1);
  t.close();
});
test.each(["open", "stop"])("%s cancels a scheduled status read", async (how) => {
  const t = tauriTransport();
  t.connect();
  await flush();
  const { attachmentId } = mocks.invoke.mock.calls.find(([cmd]) => cmd === "rpc_attach")![1];
  const notice = mocks.listen.mock.calls[0]![1];
  notice({ payload: closedNotice(attachmentId) });
  await vi.advanceTimersByTimeAsync(1999);
  if (how === "open") notice({ payload: reopened(attachmentId) });
  else t.close();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "rpc_status")).toBe(false);
  t.close();
});
test("a rejected status read for an expired lease retries with a fresh attachment", async () => {
  const ids: string[] = [];
  mocks.invoke.mockImplementation(async (cmd, { attachmentId }) => {
    if (cmd === "rpc_attach") {
      ids.push(attachmentId);
      return ids.length === 1 ? closedNotice(attachmentId) : opened(attachmentId);
    }
    if (cmd === "rpc_status") throw new Error("expired lease");
  });
  const t = tauriTransport();
  t.connect();
  await flush();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(ids).toHaveLength(2);
  expect(ids[1]).not.toBe(ids[0]);
  expect(mocks.invoke).toHaveBeenCalledWith("rpc_detach", { attachmentId: ids[0] });
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "rpc_status")).toHaveLength(1);
  t.send(jsonFrame({}));
  t.close();
});
test("stream validation copies only the outbound snapshot", async () => {
  const t = tauriTransport();
  const received = vi.fn();
  t.onFrame(received);
  t.connect();
  await flush();
  const args = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
  const raw = streamFrame(7, 0, Uint8Array.of(42));
  const incoming = streamFrame(7, 0, Uint8Array.of(42));
  const padded = new Uint8Array(raw.length + 2);
  padded.set(raw, 1);
  const outgoing = padded.subarray(1, -1);
  const slice = vi.spyOn(Uint8Array.prototype, "slice");
  try {
    args.onFrame.onmessage(fromNative(incoming, 1));
    t.send(outgoing);
    const copies = (frame: Uint8Array) =>
      slice.mock.contexts.filter((view) => view instanceof Uint8Array && view.buffer === frame.buffer).length;
    expect([copies(incoming), copies(outgoing)]).toEqual([0, 1]);
  } finally {
    slice.mockRestore();
    t.close();
  }
  expect(received).toHaveBeenCalledOnce();
  expect(received.mock.calls[0]?.[0].buffer).toBe(incoming.buffer);
  outgoing.fill(0);
  expect(mocks.invoke.mock.calls.find((c) => c[0] === "rpc_send")?.[1]).toEqual(raw);
});
test("trailing bytes fail before enqueue or delivery and only malformed input closes the connection", async () => {
  const t = tauriTransport();
  const received = vi.fn();
  const state = vi.fn();
  t.onFrame(received);
  t.onState(state);
  t.connect();
  await flush();
  const args = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
  const invalid = Uint8Array.of(...jsonFrame({}), 0);
  expect(() => t.send(invalid)).toThrow("Expected exactly one complete frame");
  expect(mocks.invoke.mock.calls.some((c) => c[0] === "rpc_send")).toBe(false);
  expect(state).toHaveBeenLastCalledWith("open");
  args.onFrame.onmessage(fromNative(invalid, 1));
  expect(received).not.toHaveBeenCalled();
  expect(state).toHaveBeenLastCalledWith("closed");
  t.close();
});
test("frame ownership is copied for both active and waiting invocations", async () => {
  const wait = deferred<void>();
  const t = tauriTransport();
  t.connect();
  await flush();
  mocks.invoke.mockImplementation((cmd) => (cmd === "rpc_send" ? wait.promise : Promise.resolve()));
  const active = jsonFrame({ a: 1 });
  const waiting = jsonFrame({ a: 2 });
  const activeCopy = active.slice();
  const waitingCopy = waiting.slice();
  t.send(active);
  t.send(waiting);
  active.fill(0);
  waiting.fill(0);
  expect(mocks.invoke.mock.calls.find((c) => c[0] === "rpc_send")?.[1]).toEqual(activeCopy);
  wait.resolve();
  await flush();
  expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_send")[1]?.[1]).toEqual(waitingCopy);
  t.close();
});
test("byte limit includes framing and active invocation", async () => {
  const t = tauriTransport();
  const state = vi.fn();
  t.onState(state);
  t.connect();
  await flush();
  mocks.invoke.mockImplementation((cmd) => (cmd === "rpc_send" ? new Promise(() => {}) : Promise.resolve()));
  const frame = encodeFrame({ kind: FRAME.json, channel: 0, body: new Uint8Array(1024 * 1024) });
  for (let i = 0; i < 7; i++) t.send(frame);
  expect(() => t.send(frame)).toThrow("queue is full");
  expect(state).toHaveBeenLastCalledWith("closed");
  t.close();
});

test("native stream ACK burst preserves ready connection, exact credit and input/close ordering", async () => {
  const t = tauriTransport();
  const client = new RpcClient(t, { version: "v", instance: "test", client: "test" });
  client.start();
  await flush();
  const args = mocks.invoke.mock.calls.find((call) => call[0] === "rpc_attach")![1];
  const receive = (frame: Uint8Array) => args.onFrame.onmessage(fromNative(frame, 1));
  receive(jsonFrame({ type: "welcome", version: "v", protocol: 1, daemonId: "daemon" }));
  const ended = vi.fn();
  const opening = client.openStream(
    "debug.echo",
    { bytes: 0 },
    {
      onData: (_bytes, ack) => ack(),
      onEnd: ended,
    },
  );
  await flush();
  const request = mocks.invoke.mock.calls
    .filter((call) => call[0] === "rpc_send")
    .map((call) => decodeFrame(call[1]))
    .filter((frame) => frame.kind === FRAME.json)
    .map((frame) => JSON.parse(new TextDecoder().decode(frame.body)))
    .find((message) => message.type === "request");
  receive(jsonFrame({ type: "response", id: request.id, result: { streamId: 9 } }));
  const stream = await opening;
  const first = deferred<void>();
  mocks.invoke.mockClear();
  mocks.invoke.mockImplementation((command) => (command === "rpc_send" ? first.promise : Promise.resolve()));
  for (let i = 0; i < 2000; i++) receive(streamFrame(9, 0, Uint8Array.of(120)));
  expect(client.state).toBe("ready");
  stream.write(Uint8Array.of(113));
  stream.end();
  first.resolve();
  await flush();
  const frames = mocks.invoke.mock.calls.filter((call) => call[0] === "rpc_send").map((call) => decodeFrame(call[1]));
  const messages = frames
    .filter((frame) => frame.kind === FRAME.control)
    .map((frame) => JSON.parse(new TextDecoder().decode(frame.body)));
  expect(messages).toEqual([
    { type: "streamCredit", stream: 9, bytes: 1 },
    { type: "streamCredit", stream: 9, bytes: 1999 },
    { type: "streamClose", stream: 9 },
  ]);
  expect(frames.map((frame) => frame.kind)).toEqual([FRAME.control, FRAME.control, FRAME.stream, FRAME.control]);
  expect(ended).toHaveBeenCalledOnce();
  expect(client.state).toBe("ready");
  client.stop();
});
