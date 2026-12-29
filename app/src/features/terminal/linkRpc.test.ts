import { RpcClient, type Transport, type TransportState } from "../../rpc/client";
import { decodeFrame, FRAME, jsonFrame, streamFrame } from "../../rpc/frame";
import { type LinkState, TerminalLink } from "./link";

const flush = async () => {
  await Promise.resolve();
  await Promise.resolve();
};
beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

function realClientFixture(earlyFin = false, readOnly = false, delay = false) {
  const frames = new Set<(bytes: Uint8Array) => void>();
  const states = new Set<(state: TransportState) => void>();
  const sent: Record<string, unknown>[] = [];
  let streamId = 0;
  const emit = (state: TransportState) => {
    for (const cb of states) cb(state);
  };
  const receive = (bytes: Uint8Array) => {
    for (const cb of frames) cb(bytes);
  };
  const transport: Transport = {
    connect: () => emit("open"),
    close: () => emit("closed"),
    send: (bytes) => {
      const frame = decodeFrame(bytes);
      if (frame.kind === FRAME.stream) return;
      const message = JSON.parse(new TextDecoder().decode(frame.body));
      sent.push(message);
      if (message.method === "terminal.attach") {
        if (delay) return;
        streamId++;
        // A synchronous transport produces early data/FIN before attach resolves.
        receive(streamFrame(streamId, earlyFin ? 1 : 0, new Uint8Array([65])));
        receive(jsonFrame({ type: "response", id: message.id, result: { streamId, cols: 132, rows: 43 } }));
      }
    },
    onFrame: (cb) => {
      frames.add(cb);
      return () => {
        frames.delete(cb);
      };
    },
    onState: (cb) => {
      states.add(cb);
      return () => {
        states.delete(cb);
      };
    },
  };
  const client = new RpcClient(transport, { version: "1.0.0-dev", instance: "test", client: "test" });
  const welcome = () => receive(jsonFrame({ type: "welcome", version: "1.0.0-dev", protocol: 1, daemonId: "d-1" }));
  const done: (() => void)[] = [];
  const sink = {
    write: vi.fn((_data: Uint8Array, ack: () => void) => {
      done.push(ack);
    }),
    reset: vi.fn(),
    resize: vi.fn(),
  };
  const linkStates: LinkState[] = [];
  const link = new TerminalLink(client, {
    id: "t1",
    readOnly,
    sink,
    onState: (s) => linkStates.push(s),
    onInputDropped: vi.fn(),
  });
  return { client, link, emit, receive, welcome, sent, done, sink, linkStates };
}
test.each(["cancelled", "late", "unanswered"])(
  "handoff owns a pending stream until %s attach settles",
  async (kind) => {
    const f = realClientFixture(false, false, true);
    f.client.start();
    f.welcome();
    const pending = f.link.open(80, 24);
    const id = f.sent.find((x) => x.method === "terminal.attach")!.id;
    const done = vi.fn();
    const released = f.link.suspend().then(done);
    expect(f.sent).toContainEqual({ type: "cancel", id });
    await vi.advanceTimersByTimeAsync(9999);
    expect(done).not.toHaveBeenCalled();
    if (kind === "cancelled") f.receive(jsonFrame({ type: "response", id, error: { code: "cancelled" } }));
    if (kind === "late") {
      f.receive(streamFrame(1, 0, new Uint8Array([65])));
      f.receive(jsonFrame({ type: "response", id, result: { streamId: 1, cols: 80, rows: 24 } }));
    }
    await vi.advanceTimersByTimeAsync(1);
    expect(done).toHaveBeenCalledOnce();
    await Promise.all([pending, released]);
    expect(f.client.state).toBe(kind === "unanswered" ? "reconnecting" : "ready");
    expect(f.sink.write).not.toHaveBeenCalled();
    expect(f.sent.filter((m) => m.type === "streamClose")).toHaveLength(kind === "late" ? 1 : 0);
    f.link.dispose();
    f.client.stop();
  },
);
test("a suspended terminal never credits stale output while the daemon confirms its last input", async () => {
  const f = realClientFixture(false, false, true);
  f.client.start();
  f.welcome();
  const opening = f.link.open(80, 24);
  const id = f.sent.at(-1)!.id;
  f.receive(jsonFrame({ type: "response", id, result: { streamId: 1, cols: 80, rows: 24, inputDrain: true } }));
  await opening;
  f.receive(streamFrame(1, 0, new Uint8Array([65])));
  f.link.input("a");
  const done = vi.fn();
  const closed = f.link.suspend().then(done);
  const wait = f.sent.at(-1)!;
  expect(wait.method).toBe("terminal.wait_input");
  f.done[0]!();
  f.receive(streamFrame(1, 0, new Uint8Array([66])));
  await flush();
  expect(done).not.toHaveBeenCalled();
  expect(f.sink.write).toHaveBeenCalledOnce();
  expect(f.sent.some((m) => m.type === "streamCredit")).toBe(false);
  f.receive(jsonFrame({ type: "response", id: wait.id, result: { drained: true } }));
  await closed;
  expect(f.sent.at(-1)).toEqual({ type: "streamClose", stream: 1 });
  f.link.dispose();
  f.client.stop();
});

test("actual RpcClient early data and reset ordering reattach safely without stale credit", async () => {
  const f = realClientFixture();
  f.client.start();
  await f.link.open(80, 24);
  f.welcome();
  await flush();
  expect(f.linkStates.at(-1)).toBe("live");
  expect(f.sink.write).toHaveBeenCalledOnce();
  expect(f.sent.filter((m) => m.type === "streamCredit")).toHaveLength(0);
  f.emit("closed");
  expect(f.linkStates.at(-1)).toBe("lost");
  f.emit("open");
  f.welcome();
  await flush();
  expect(f.linkStates.at(-1)).toBe("live");
  expect(f.sink.reset).toHaveBeenCalledOnce();
  f.done[0]!();
  expect(f.sent.filter((m) => m.type === "streamCredit")).toHaveLength(0);
  f.done[1]!();
  expect(f.sent.filter((m) => m.type === "streamCredit")).toEqual([{ type: "streamCredit", stream: 2, bytes: 1 }]);
  f.link.dispose();
  f.client.stop();
});
test("actual RpcClient buffered FIN cannot set a terminal live after onEnd", async () => {
  const f = realClientFixture(true);
  f.client.start();
  f.welcome();
  await f.link.open(80, 24);
  expect(f.sink.write).toHaveBeenCalledOnce();
  expect(f.linkStates).not.toContain("live");
  await vi.advanceTimersByTimeAsync(10000);
  expect(f.sent.filter((m) => m.method === "terminal.attach")).toHaveLength(2);
  expect(f.linkStates.at(-1)).toBe("lost");
  f.link.dispose();
  f.client.stop();
});

test("actual RpcClient applies read-only grid before buffered ANSI and credits after render", async () => {
  const f = realClientFixture(false, true);
  const order: string[] = [];
  f.sink.resize.mockImplementation(() => {
    order.push("size");
  });
  f.sink.write.mockImplementation((_bytes, done) => {
    order.push("write");
    f.done.push(done);
  });
  f.client.start();
  f.welcome();
  await f.link.open(80, 24);
  expect(f.sink.resize).toHaveBeenCalledExactlyOnceWith(132, 43);
  expect(order).toEqual(["size", "write"]);
  expect(f.sent.filter((m) => m.type === "streamCredit")).toHaveLength(0);
  f.done[0]!();
  expect(f.sent.filter((m) => m.type === "streamCredit")).toEqual([{ type: "streamCredit", stream: 1, bytes: 1 }]);
  f.link.dispose();
  f.client.stop();
});
