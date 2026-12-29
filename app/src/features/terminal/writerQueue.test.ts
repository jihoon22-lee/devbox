import { RpcClient } from "../../rpc/client";
import { decodeFrame, FRAME, jsonFrame, parseStreamFrame, streamFrame } from "../../rpc/frame";
import { tauriTransport } from "../../rpc/transport-tauri";
import { TerminalLink } from "./link";
import { ownWriter } from "./writer";

const native = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));

function deferred() {
  let resolve!: () => void;
  let reject!: (reason: Error) => void;
  const promise = new Promise<void>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

// Each window has a separate RpcClient and sender. They share the Web Lock
// until the previous window's callback returns, as in the browser.
function webLocks() {
  let held: Promise<void> | undefined;
  const request = async (_name: string, options: LockOptions, run: LockGrantedCallback) => {
    if (options.ifAvailable && held) return run(null);
    const before = held;
    const release = deferred();
    held = release.promise;
    await before;
    try {
      if (!options.signal?.aborted) await run({} as Lock);
    } finally {
      if (held === release.promise) held = undefined;
      release.resolve();
    }
  };
  vi.stubGlobal("navigator", { locks: { request } });
  const channels = new Set<Channel>();
  class Channel {
    onmessage?: (event: MessageEvent) => void;
    constructor() {
      channels.add(this);
    }
    postMessage(data: string) {
      for (const other of channels) if (other !== this) other.onmessage?.(new MessageEvent("message", { data }));
    }
    close() {
      channels.delete(this);
    }
  }
  vi.stubGlobal("BroadcastChannel", Channel);
}

const settle = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const cleanup: (() => void)[] = [];
beforeEach(() => {
  vi.useFakeTimers();
  webLocks();
  native.listen.mockReset().mockResolvedValue(() => {});
  native.invoke.mockReset();
});
afterEach(async () => {
  for (const dispose of cleanup.splice(0)) dispose();
  await settle();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

async function setup(
  delayedDetach?: Promise<void>,
  delayedAttach?: Promise<void>,
  inputDrain = false,
  keys = ["a", "\r"],
) {
  const leases = new Map<string, { window: string; channelId: number; deliver(frame: Uint8Array): void }>();
  const first = deferred();
  const close = deferred();
  const later = deferred();
  const accepted: string[] = [];
  let confirm!: () => void;
  let count = 0;
  let bridgeId = "1";
  let nextChannel = 0;
  const notify = (state: "closed" | "open", revision: string) => {
    if (state === "open") bridgeId = revision;
    const windows = native.invoke.mock.calls.filter(([name]) => name === "rpc_attach");
    for (const [index, [, { attachmentId }]] of windows.entries()) {
      const lease = leases.get(attachmentId);
      if (!lease) continue;
      if (state === "open") lease.channelId = ++nextChannel;
      const payload = { attachmentId, bridgeId, channelId: lease.channelId, state, revision };
      native.listen.mock.calls[index]![1]({ payload });
    }
  };
  native.invoke.mockImplementation(async (command, args, opts) => {
    if (command === "rpc_attach") {
      // Reattaching window A replaces its lease in the native mux.
      if (count >= 2) for (const [id, lease] of leases) if (lease.window === "A") leases.delete(id);
      const lease = {
        window: ++count === 1 ? "A" : count === 2 ? "B" : "replacement",
        channelId: ++nextChannel,
        deliver: (frame: Uint8Array) => {
          new DataView(frame.buffer, frame.byteOffset, frame.byteLength).setUint32(5, lease.channelId, true);
          args.onFrame.onmessage(frame.buffer);
        },
      };
      const { attachmentId } = args;
      leases.set(attachmentId, lease);
      return { attachmentId, bridgeId, channelId: lease.channelId, state: "open", revision: bridgeId };
    }
    if (command === "rpc_detach") {
      const lease = leases.get(args.attachmentId);
      if (lease?.window === "A" && delayedDetach) {
        const once = delayedDetach;
        delayedDetach = undefined;
        await once;
      }
      if (leases.delete(args.attachmentId) && lease) accepted.push(lease.window + ":detach");
      return;
    }
    const id = opts.headers["x-devbox-attachment"];
    const { window, deliver } = leases.get(id)!;
    const frame = decodeFrame(args);
    if (frame.kind === FRAME.stream) {
      const { flags, data } = parseStreamFrame(frame.body);
      const text = flags === 1 ? "FIN" : new TextDecoder().decode(data);
      if (window === "A" && text === "a") await first.promise;
      if (opts.headers["x-devbox-bridge"] !== bridgeId) throw new Error("expired bridge");
      if (!leases.has(id)) throw new Error("expired lease");
      accepted.push(window + ":" + text);
      return;
    }
    const msg = JSON.parse(new TextDecoder().decode(frame.body));
    if (msg.type === "hello") deliver(jsonFrame({ type: "welcome", protocol: 1, version: "v", daemonId: "d" }));
    if (msg.method === "terminal.attach") {
      accepted.push(window + ":attach");
      if (window === "A") await delayedAttach;
      const result = {
        streamId: msg.params.id === "other" ? 3 : window === "A" ? 1 : 2,
        cols: 80,
        rows: 24,
        extendedKeys: false,
        inputDrain: window === "A" && inputDrain,
      };
      deliver(jsonFrame({ type: "response", id: msg.id, result }));
    }
    if (msg.method === "terminal.wait_input") {
      accepted.push(window + ":wait");
      confirm = () => deliver(jsonFrame({ type: "response", id: msg.id, result: { drained: true } }));
    }
    if (msg.type === "streamClose" && window === "A") {
      await close.promise;
      if (!leases.has(id)) throw new Error("expired lease");
      accepted.push("A:close");
    }
    if (msg.method === "system.ping") await later.promise;
  });
  const start = async (second: boolean) => {
    const client = new RpcClient(tauriTransport(), { version: "v", instance: "test", client: "test" });
    client.start();
    await settle();
    expect(client.state).toBe("ready");
    const unconfirmed = vi.fn();
    const write = vi.fn((_bytes: Uint8Array, ack: () => void) => ack());
    const link = new TerminalLink(client, {
      id: "shared",
      readOnly: false,
      sink: { write, reset() {} },
      onInputDropped: vi.fn(),
      onInputUnconfirmed: unconfirmed,
      onState: (state) => {
        if (second && state === "live") link.input("b");
      },
    });
    const writer = ownWriter("shared", false, {
      open: () => void link.open(80, 24),
      suspend: () => link.suspend(),
      elsewhere: vi.fn(),
      failed: vi.fn(),
    })!;
    const leave = () => {
      link.dispose();
      writer.dispose();
    };
    cleanup.push(() => {
      leave();
      client.stop();
    });
    await settle();
    return { client, link, writer, leave, unconfirmed, write };
  };
  const a = await start(false);
  const b = await start(true);
  expect(accepted).toEqual(["A:attach"]);
  if (!delayedAttach) for (const key of keys) a.link.input(key);
  const output = (data: Uint8Array, flags = 0) =>
    [...leases.values()].find((lease) => lease.window === "A")!.deliver(streamFrame(1, flags, data));
  const finish = (data = new Uint8Array()) => output(data, 1);
  return { a, b, accepted, first, close, later, notify, output, finish, confirmInput: () => confirm() };
}

test.each(["take", "unmount"])("%s keeps the writer until both PTY receipt and native close", async (how) => {
  const { a, b, accepted, first, close, confirmInput } = await setup(undefined, undefined, true);
  if (how === "take") b.writer.take();
  else a.leave();
  await settle();
  first.resolve();
  await settle();
  const waiting = ["A:attach", "A:a", "A:\r", "A:FIN", "A:wait"];
  expect(accepted).toEqual(waiting);
  expect(a.link.inputTarget).toBeUndefined();
  expect(b.link.inputTarget).toBeUndefined();
  if (how === "take") close.resolve();
  else confirmInput();
  await settle();
  expect(accepted).toEqual(waiting);
  if (how === "take") confirmInput();
  else close.resolve();
  await settle();
  expect(a.unconfirmed).not.toHaveBeenCalled();
  expect(accepted).toEqual([...waiting, "A:close", "B:attach", "B:b"]);
});

test.each(["input", "close"])("a stalled %s shares one ten-second handoff deadline with the receipt", async (stall) => {
  const { a, b, accepted, first, close, confirmInput } = await setup(undefined, undefined, true);
  b.writer.take();
  await settle();
  const before = ["A:attach"];
  if (stall === "close") {
    first.resolve();
    await settle(8000);
    confirmInput();
    before.push("A:a", "A:\r", "A:FIN", "A:wait");
  }
  await settle(stall === "input" ? 9999 : 1999);
  expect(accepted).toEqual(before);
  expect(a.client.state).toBe("ready");
  expect(a.unconfirmed).not.toHaveBeenCalled();
  expect(b.link.inputTarget).toBeUndefined();
  await settle(1);
  expect(a.client.state).toBe("reconnecting");
  expect(b.client.state).toBe("ready");
  const after = [...before, "A:detach", "B:attach", "B:b"];
  expect(accepted).toEqual(after);
  first.resolve();
  close.resolve();
  await settle(10_000);
  expect(a.client.state).toBe("ready");
  expect(a.unconfirmed).toHaveBeenCalledTimes(stall === "input" ? 1 : 0);
  expect(accepted).toEqual(after);
});

test.each(["take", "unmount"])("%s keeps the lock through earlier input and native streamClose", async (how) => {
  const { a, b, accepted, first, close, later } = await setup();
  if (how === "take") b.writer.take();
  else a.leave();
  await settle();
  expect(a.link.inputTarget).toBeUndefined();
  expect.soft(b.link.inputTarget).toBeUndefined();
  first.resolve();
  await settle();
  expect.soft(accepted).toEqual(["A:attach", "A:a", "A:\r"]);
  // An unrelated request after streamClose must not extend the wait.
  void a.client.call("system.ping", {}).catch(() => {});
  close.resolve();
  await settle();
  expect(a.unconfirmed).not.toHaveBeenCalled();
  expect(accepted).toEqual(["A:attach", "A:a", "A:\r", "A:close", "B:attach", "B:b"]);
  await settle(10_000);
  expect(a.client.state).toBe("ready");
  later.resolve();
});

test("a numbered stream returned after cancellation must finish its native close too", async () => {
  const reply = deferred();
  const { b, accepted, close } = await setup(undefined, reply.promise);
  b.writer.take();
  await settle();
  reply.resolve();
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  close.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:close", "B:attach", "B:b"]);
});

test.each(["failure", "timeout"])("a stalled sender's %s retires only its own lease", async (mode) => {
  const { a, b, accepted, first } = await setup();
  b.writer.take();
  await settle(9999);
  expect.soft(b.link.inputTarget).toBeUndefined();
  if (mode === "failure") first.reject(new Error("closed"));
  await settle(1);
  expect(a.client.state).toBe("reconnecting");
  expect(b.client.state).toBe("ready");
  first.resolve();
  await settle(200);
  expect(a.client.state).toBe("ready");
  expect(a.unconfirmed).toHaveBeenCalledOnce();
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
});

test.each(["detached", "replaced"])("an expired sender waits until its native lease is %s", async (mode) => {
  const detach = deferred();
  const { a, b, accepted, first } = await setup(detach.promise);
  b.writer.take();
  await settle(10_000);
  expect(a.client.state).toBe("reconnecting");
  expect.soft(b.link.inputTarget).toBeUndefined();
  if (mode === "detached") detach.resolve();
  else detach.reject(new Error("no confirmation"));
  await settle(199);
  if (mode === "replaced") expect(b.link.inputTarget).toBeUndefined();
  await settle(1);
  expect(a.client.state).toBe("ready");
  first.resolve();
  await settle();
  expect(accepted.slice(-2)).toEqual(["B:attach", "B:b"]);
});

test("a late key rejected before native detach cannot disrupt the other window", async () => {
  const detach = deferred();
  const { a, b, accepted, first, notify } = await setup(detach.promise);
  b.writer.take();
  await settle();
  notify("open", "3"); // The closed notice has not arrived yet.
  expect(a.client.state).toBe("reconnecting");
  first.resolve();
  await settle(199);
  expect(accepted).toEqual(["A:attach"]);
  expect(b.link.inputTarget).toBeUndefined();
  expect(b.client.state).toBe("ready");
  detach.resolve();
  await settle(1);
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
  expect(a.client.state).toBe("ready");
  expect(b.client.state).toBe("ready");
});

test.each([254, 255])("overflow with %i more keys cannot bypass lease retirement", async (count) => {
  const detach = deferred();
  const { a, b, accepted } = await setup(detach.promise);
  // 256 frames including the stalled "a" and queued Enter. The overflow
  // happens either in streamClose or in the last input just before it.
  for (let n = 0; n < count; n++) a.link.input("x");
  b.writer.take();
  await settle();
  expect(a.client.state).toBe("reconnecting");
  expect.soft(b.link.inputTarget).toBeUndefined();
  detach.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
});

test("stopping the RPC provider before its terminal also waits for native detach", async () => {
  const detach = deferred();
  const { a, b, accepted } = await setup(detach.promise);
  a.client.stop();
  a.leave();
  await settle();
  expect.soft(b.link.inputTarget).toBeUndefined();
  detach.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
});

test.each(["before", "during"])("bridge restart %s a take cannot reuse a lease with an in-flight key", async (when) => {
  const detach = deferred();
  const { a, b, accepted, first, notify } = await setup(detach.promise);
  if (when === "during") {
    b.writer.take();
    await settle();
  }
  notify("closed", "2");
  if (when === "before") b.writer.take();
  notify("open", "3");
  await settle(199);
  expect.soft(b.link.inputTarget).toBeUndefined();
  await settle(1);
  expect(a.client.state).toBe("ready");
  expect(b.link.inputTarget).toBeDefined();
  first.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "B:attach", "B:b"]);
  detach.resolve();
  await settle(10_000);
  expect(a.unconfirmed).toHaveBeenCalledOnce();
  expect(a.client.state).toBe("ready");
  expect(b.client.state).toBe("ready");
});

test("an unanswered writable attach keeps its lock until native retirement after the cancellation timeout", async () => {
  const reply = deferred();
  const detach = deferred();
  const { a, b, accepted } = await setup(detach.promise, reply.promise);
  b.writer.take();
  await settle(10_000);
  expect(a.client.state).toBe("reconnecting");
  expect.soft(b.link.inputTarget).toBeUndefined();
  detach.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
  reply.resolve();
  await settle(200);
  expect(a.client.state).toBe("ready");
  expect(accepted.at(-1)).toBe("B:b");
});

test.each(["take", "unmount", "legacy"])("a remote FIN before %s warns once after the queued input", async (how) => {
  const { a, b, accepted, first, finish } = await setup(undefined, undefined, how !== "legacy");
  finish();
  if (how === "unmount") a.leave();
  else b.writer.take();
  await settle();
  expect.soft(b.link.inputTarget).toBeUndefined();
  expect(a.unconfirmed).not.toHaveBeenCalled();
  first.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:a", "A:\r", "B:attach", "B:b"]);
  expect(a.unconfirmed).toHaveBeenCalledOnce();
  expect(b.unconfirmed).not.toHaveBeenCalled();
});

test.each(["legacy", "renderer", "sent"])("a FIN racing native close checks only pending input (%s)", async (mode) => {
  const { a, b, accepted, first, close, finish, output } = await setup(undefined, undefined, mode === "renderer");
  if (mode === "renderer") {
    a.write.mockImplementationOnce(() => {
      throw new Error("renderer failed");
    });
    output(Uint8Array.of(42)); // Local close without a receipt, even on a capable daemon.
  }
  b.writer.take();
  await settle();
  expect(a.link.inputTarget).toBeUndefined();
  if (mode !== "sent") finish();
  first.resolve();
  await settle();
  if (mode === "sent") finish();
  expect(b.link.inputTarget).toBeUndefined();
  expect(a.unconfirmed).not.toHaveBeenCalled();
  close.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:a", "A:\r", "A:close", "B:attach", "B:b"]);
  expect(a.unconfirmed).toHaveBeenCalledTimes(mode === "sent" ? 0 : 1);
});

test("a renderer failure on the final frame cannot hide FIN or enqueue another close", async () => {
  const { a, b, accepted, first, close, finish } = await setup(undefined, undefined, true);
  a.write.mockImplementationOnce(() => {
    throw new Error("renderer failed");
  });
  finish(Uint8Array.of(42));
  expect(a.write).toHaveBeenCalledOnce();
  b.writer.take();
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  first.resolve();
  close.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:a", "A:\r", "B:attach", "B:b"]);
  expect(a.unconfirmed).toHaveBeenCalledOnce();
});

test("a remote FIN also catches a single key waiting behind a request", async () => {
  const { a, b, accepted, later, finish } = await setup(undefined, undefined, true, []);
  void a.client.call("system.ping", {}).catch(() => {});
  a.link.input("\r");
  finish();
  b.writer.take();
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  later.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:\r", "B:attach", "B:b"]);
  expect(a.unconfirmed).toHaveBeenCalledOnce();
});

test("a rejected in-flight key before handoff warns once after native retirement", async () => {
  const detach = deferred();
  const { a, b, accepted, first } = await setup(detach.promise, undefined, true, ["a"]);
  first.reject(new Error("unknown delivery"));
  await settle();
  b.writer.take();
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  expect(a.unconfirmed).not.toHaveBeenCalled();
  detach.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
  expect(a.unconfirmed).toHaveBeenCalledOnce();
});

test.each(["take", "unmount"])("%s after a renderer error waits and warns once for lost input", async (how) => {
  const detach = deferred();
  const { a, b, accepted, first, output } = await setup(detach.promise, undefined, true);
  a.write.mockImplementationOnce(() => {
    throw new Error("renderer failed");
  });
  output(Uint8Array.of(42));
  expect(a.link.inputTarget).toBeUndefined();
  if (how === "take") b.writer.take();
  else a.leave();
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  first.reject(new Error("unknown delivery"));
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  expect(a.unconfirmed).not.toHaveBeenCalled();
  detach.resolve();
  await settle();
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
  expect(a.unconfirmed).toHaveBeenCalledOnce();
  expect(b.unconfirmed).not.toHaveBeenCalled();
});

test.each(["empty", "sent"])("FIN with %s input ignores another writer, a request and credit", async (mode) => {
  const { a, b, first, later, output, finish } = await setup(undefined, undefined, true, mode === "empty" ? [] : ["x"]);
  await settle();
  const other = await a.client.openStream(
    "terminal.attach",
    { id: "other", cols: 80, rows: 24, readOnly: false },
    { onData: vi.fn(), onEnd: vi.fn() },
  );
  other.write(Uint8Array.of(97)); // "a" blocks only this second stream on A's sender.
  void a.client.call("system.ping", {}).catch(() => {});
  output(Uint8Array.of(42)); // Return one byte of credit on the original stream.
  finish();
  b.writer.take();
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  first.resolve();
  later.resolve();
  await settle();
  expect(b.link.inputTarget).toBeDefined();
  expect(a.unconfirmed).not.toHaveBeenCalled();
});

test("a stopped provider retries a rejected detach for the same lease without reopening it", async () => {
  const detach = deferred();
  const { a, b, accepted } = await setup(detach.promise);
  a.client.stop();
  a.leave();
  detach.reject(new Error("unknown detach result"));
  await settle();
  expect(b.link.inputTarget).toBeUndefined();
  await settle(1000);
  expect(accepted).toEqual(["A:attach", "A:detach", "B:attach", "B:b"]);
  expect(native.invoke.mock.calls.filter(([cmd]) => cmd === "rpc_attach")).toHaveLength(2);
  const ids = native.invoke.mock.calls.filter(([cmd]) => cmd === "rpc_detach").map(([, args]) => args.attachmentId);
  expect(ids).toEqual([ids[0], ids[0]]);
});
