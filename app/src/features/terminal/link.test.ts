import { type ClientState, RpcClient, RpcError, type Transport, type TransportState } from "../../rpc/client";
import type { ClientStream, StreamHandlers } from "../../rpc/client-streams";
import { decodeFrame, FRAME, jsonFrame, streamFrame } from "../../rpc/frame";
import type { Methods } from "../../rpc/gen/rpc";
import { type LinkState, TerminalLink } from "./link";

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}
type Opened = ClientStream & { result: Methods["terminal.attach"]["result"] };
function fixture(state: ClientState = "ready") {
  const stateCallbacks = new Set<(state: ClientState) => void>();
  const opened: { handlers: StreamHandlers; stream: Opened; pending: ReturnType<typeof deferred<Opened>> }[] = [];
  let automatic = true;
  let extendedKeys = true;
  let early: ((handlers: StreamHandlers) => void) | undefined;
  const client = {
    state,
    onState: (callback: (state: ClientState) => void) => {
      stateCallbacks.add(callback);
      return () => {
        stateCallbacks.delete(callback);
      };
    },
    call: vi.fn().mockResolvedValue({}),
    openStream: vi.fn(
      (
        _method: "terminal.attach",
        _params: Methods["terminal.attach"]["params"],
        handlers: StreamHandlers & { onOpened?: (result: Opened["result"]) => void },
      ) => {
        const id = opened.length + 1;
        const stream: Opened = {
          streamId: id,
          result: { streamId: id, cols: 132, rows: 43, extendedKeys },
          write: vi.fn(),
          end: vi.fn(() => handlers.onEnd()),
        };
        const pending = deferred<Opened>();
        opened.push({ handlers, stream, pending });
        handlers.onOpened?.(stream.result);
        early?.(handlers);
        if (automatic) pending.resolve(stream);
        return pending.promise;
      },
    ),
  };
  const done: (() => void)[] = [];
  const sink = {
    write: vi.fn((_data: Uint8Array, ack: () => void) => {
      done.push(ack);
    }),
    reset: vi.fn(),
    resize: vi.fn(),
  };
  const states: LinkState[] = [];
  const dropped = vi.fn();
  const make = (readOnly = false) =>
    new TerminalLink(client as unknown as RpcClient, {
      id: "t1",
      readOnly,
      sink,
      onState: (state) => states.push(state),
      onInputDropped: dropped,
    });
  return {
    client,
    opened,
    done,
    sink,
    states,
    dropped,
    make,
    manual: () => {
      automatic = false;
    },
    /** What the next attach results say about the daemon's tmux. */
    extended: (on: boolean) => {
      extendedKeys = on;
    },
    early: (callback: (handlers: StreamHandlers) => void) => {
      early = callback;
    },
    state: (state: ClientState) => {
      client.state = state;
      for (const cb of stateCallbacks) cb(state);
    },
  };
}
const flush = async () => {
  await Promise.resolve();
  await Promise.resolve();
};
beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("attaches, credits only after rendering, writes text/raw bytes and coalesces dimensions", async () => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  expect(f.states).toEqual(["connecting", "live"]);
  expect(f.client.openStream).toHaveBeenCalledWith(
    "terminal.attach",
    { id: "t1", cols: 80, rows: 24, readOnly: false },
    expect.anything(),
  );
  const ack = vi.fn();
  f.opened[0]!.handlers.onData(new Uint8Array([65]), ack);
  expect(ack).not.toHaveBeenCalled();
  f.done[0]!();
  f.done[0]!();
  expect(ack).toHaveBeenCalledOnce();
  link.input("한글\r");
  link.input(new Uint8Array([0x80, 0xff]));
  expect(f.opened[0]!.stream.write).toHaveBeenNthCalledWith(1, new TextEncoder().encode("한글\r"));
  expect(f.opened[0]!.stream.write).toHaveBeenNthCalledWith(2, new Uint8Array([0x80, 0xff]));
  link.resize(100, 30);
  link.resize(120, 40);
  await vi.advanceTimersByTimeAsync(100);
  expect(f.client.call).toHaveBeenCalledExactlyOnceWith("terminal.resize", { streamId: 1, cols: 120, rows: 40 });
  link.input("after");
  expect(f.opened[0]!.stream.write).toHaveBeenCalledTimes(3);
  expect(f.states.at(-1)).toBe("live");
  link.dispose();
});
test("the extended-keys flag is the live attachment's own result", async () => {
  const f = fixture();
  const link = f.make();
  expect(link.extendedKeys).toBe(false);
  f.manual();
  const opening = link.open(80, 24);
  // Known from onOpened, but no key can reach tmux before the attachment is live.
  expect(link.extendedKeys).toBe(false);
  f.opened[0]!.pending.resolve(f.opened[0]!.stream);
  await opening;
  expect(f.states.at(-1)).toBe("live");
  expect(link.extendedKeys).toBe(true);
  // While reconnecting there is no tmux to ask, and the next daemon may run another tmux.
  f.state("reconnecting");
  expect(link.extendedKeys).toBe(false);
  f.extended(false);
  f.state("ready");
  await flush();
  f.opened[1]!.pending.resolve(f.opened[1]!.stream);
  await flush();
  expect(f.states.at(-1)).toBe("live");
  expect(link.extendedKeys).toBe(false);
  link.dispose();
  expect(link.extendedKeys).toBe(false);
});
test("initial open waits for ready with no immediate onState callback", async () => {
  const f = fixture("connecting");
  const link = f.make();
  await link.open(80, 24);
  expect(f.opened).toHaveLength(0);
  f.state("ready");
  await flush();
  expect(f.opened).toHaveLength(1);
  expect(f.states.at(-1)).toBe("live");
  expect(f.sink.reset).not.toHaveBeenCalled();
  link.dispose();
});
test("reset onEnd before client state changes remains recoverable; old data/acks/resizes are discarded", async () => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  const ack = vi.fn();
  f.opened[0]!.handlers.onData(new Uint8Array([65]), ack);
  link.resize(120, 40);
  f.opened[0]!.handlers.onEnd(); // RpcClient.reset invokes this while state is still ready.
  f.state("reconnecting");
  link.input("a");
  link.input("b");
  expect(f.dropped).toHaveBeenCalledOnce();
  f.state("ready");
  await flush();
  expect(f.opened).toHaveLength(2);
  expect(f.sink.reset).toHaveBeenCalledOnce();
  f.done[0]!();
  f.opened[0]!.handlers.onData(new Uint8Array([66]), vi.fn());
  expect(ack).not.toHaveBeenCalled();
  expect(f.sink.write).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(100);
  expect(f.client.call).not.toHaveBeenCalled();
  expect(f.client.openStream.mock.calls[1]?.[1]).toMatchObject({ cols: 120, rows: 40 });
  f.state("reconnecting");
  link.input("c");
  expect(f.dropped).toHaveBeenCalledTimes(2);
  link.dispose();
});
test("read-only calls never send input or resize", async () => {
  const f = fixture();
  const link = f.make(true);
  await link.open(80, 24);
  link.input("a");
  link.input(new Uint8Array([255]));
  link.resize(120, 40);
  await vi.advanceTimersByTimeAsync(100);
  expect(f.opened[0]!.stream.write).not.toHaveBeenCalled();
  expect(f.client.call).not.toHaveBeenCalled();
  f.state("reconnecting");
  link.input("b");
  expect(f.dropped).not.toHaveBeenCalled();
  link.dispose();
});
test("obsolete pending opens and not_found failures cannot replace a newer stream", async () => {
  const f = fixture();
  f.manual();
  const link = f.make();
  const first = link.open(80, 24);
  const second = link.open(100, 30);
  f.opened[1]!.pending.resolve(f.opened[1]!.stream);
  await second;
  f.opened[0]!.pending.resolve(f.opened[0]!.stream);
  await first;
  expect(f.opened[0]!.stream.end).toHaveBeenCalledOnce();
  expect(f.states.at(-1)).toBe("live");
  const third = link.open(120, 40);
  const fourth = link.open(140, 50);
  f.opened[3]!.pending.resolve(f.opened[3]!.stream);
  await fourth;
  f.opened[2]!.pending.reject(new RpcError("terminal.not_found"));
  await third;
  expect(f.states.at(-1)).toBe("live");
  link.dispose();
});
test("pending attachment adopts latest dimensions once live", async () => {
  const f = fixture();
  f.manual();
  const link = f.make();
  const opening = link.open(80, 24);
  link.resize(120, 40);
  await vi.advanceTimersByTimeAsync(100);
  expect(f.client.call).not.toHaveBeenCalled();
  f.opened[0]!.pending.resolve(f.opened[0]!.stream);
  await opening;
  await vi.advanceTimersByTimeAsync(100);
  expect(f.client.call).toHaveBeenCalledWith("terminal.resize", { streamId: 1, cols: 120, rows: 40 });
  link.dispose();
});
test("early FIN never becomes live; bounded reattach detects terminal.not_found", async () => {
  const f = fixture();
  f.early((h) => h.onEnd());
  const link = f.make();
  await link.open(80, 24);
  expect(f.states).not.toContain("live");
  f.client.openStream.mockRejectedValueOnce(new RpcError("terminal.not_found"));
  await vi.advanceTimersByTimeAsync(100);
  expect(f.states.at(-1)).toBe("ended");
  f.state("reconnecting");
  f.state("ready");
  await flush();
  expect(f.client.openStream).toHaveBeenCalledTimes(2);
  link.dispose();
});
test("repeated EOF while ready does not hot-loop or leave connecting", async () => {
  const f = fixture();
  f.early((h) => h.onEnd());
  const link = f.make();
  await link.open(80, 24);
  await vi.advanceTimersByTimeAsync(10000);
  expect(f.client.openStream).toHaveBeenCalledTimes(2);
  expect(f.states.at(-1)).toBe("lost");
  link.dispose();
});
test("sink failure closes current/pending stream without acknowledging or becoming live", async () => {
  const f = fixture();
  const ack = vi.fn();
  f.sink.write.mockImplementation(() => {
    throw new Error("renderer failed");
  });
  f.early((h) => h.onData(new Uint8Array([65]), ack));
  const link = f.make();
  await link.open(80, 24);
  expect(f.opened[0]!.stream.end).toHaveBeenCalledOnce();
  expect(ack).not.toHaveBeenCalled();
  expect(f.states.at(-1)).toBe("lost");
  await vi.advanceTimersByTimeAsync(1000);
  expect(f.opened).toHaveLength(1);
  link.dispose();
});
test("dispose during pending attach closes late handle and ignores all subsequent callbacks", async () => {
  const f = fixture();
  f.manual();
  const link = f.make();
  const opening = link.open(80, 24);
  link.dispose();
  f.opened[0]!.pending.resolve(f.opened[0]!.stream);
  await opening;
  const states = [...f.states];
  f.opened[0]!.handlers.onData(new Uint8Array([65]), vi.fn());
  f.state("ready");
  link.input("a");
  link.resize(120, 40);
  await vi.advanceTimersByTimeAsync(1000);
  expect(f.opened[0]!.stream.end).toHaveBeenCalledOnce();
  expect(f.sink.write).not.toHaveBeenCalled();
  expect(f.states).toEqual(states);
  expect(f.dropped).not.toHaveBeenCalled();
});
test("a synchronous input send disconnect warns once immediately", async () => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  vi.mocked(f.opened[0]!.stream.write).mockImplementation(() => f.state("reconnecting"));
  link.input("a");
  link.input("b");
  expect(f.dropped).toHaveBeenCalledOnce();
  expect(f.states.at(-1)).toBe("lost");
  link.dispose();
});
test("sink reset disposal prevents reattach and state callbacks can dispose before opening", async () => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  f.state("reconnecting");
  f.sink.reset.mockImplementation(() => link.dispose());
  f.state("ready");
  await flush();
  expect(f.opened).toHaveLength(1);
  const other = fixture();
  let disposed!: TerminalLink;
  disposed = new TerminalLink(other.client as unknown as RpcClient, {
    id: "t1",
    readOnly: false,
    sink: other.sink,
    onState: () => disposed.dispose(),
    onInputDropped: vi.fn(),
  });
  await disposed.open(80, 24);
  expect(other.opened).toHaveLength(0);
});
test("resize rejection leaves sibling streams live and disposal suppresses late credit and retries", async () => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  const ack = vi.fn();
  f.opened[0]!.handlers.onData(new Uint8Array([65]), ack);
  const sibling = f.make();
  await sibling.open(80, 24);
  f.client.call.mockRejectedValueOnce(new RpcError("connection_lost"));
  link.resize(100, 30);
  await vi.advanceTimersByTimeAsync(100);
  link.dispose();
  await vi.advanceTimersByTimeAsync(1000);
  f.done[0]!();
  expect(ack).not.toHaveBeenCalled();
  expect(f.opened).toHaveLength(2);
  sibling.input("peer");
  expect(f.opened[1]!.stream.write).toHaveBeenCalledOnce();
  sibling.dispose();
});

test.each([
  new RpcError("internal"),
  new RpcError("cancelled"),
  new RpcError("terminal.not_found", { id: "1" }),
  new DOMException("resize", "TimeoutError"),
])("resize rejection without FIN blocks input and probes once with the latest grid (%s)", async (error) => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  const old = f.opened[0]!;
  const ack = vi.fn();
  old.handlers.onData(new Uint8Array([65]), ack);
  f.client.call.mockRejectedValueOnce(error);
  link.resize(100, 30);
  await vi.advanceTimersByTimeAsync(100);
  link.input("lost");
  link.input(new Uint8Array([255]));
  expect(old.stream.write).not.toHaveBeenCalled();
  expect(old.stream.end).toHaveBeenCalledOnce();
  expect(f.states.at(-1)).toBe("lost");
  expect(link.extendedKeys).toBe(false);
  expect(f.dropped).toHaveBeenCalledOnce();
  f.done[0]!();
  expect(ack).not.toHaveBeenCalled();
  link.resize(120, 40);
  old.handlers.onEnd();
  await vi.advanceTimersByTimeAsync(100);
  expect(f.client.openStream).toHaveBeenCalledTimes(2);
  expect(f.client.openStream.mock.calls[1]?.[1]).toEqual({ id: "t1", cols: 120, rows: 40, readOnly: false });
  expect(f.states.at(-1)).toBe("live");
  const next = f.opened[1]!.stream;
  link.input("new");
  expect(next.write).toHaveBeenCalledExactlyOnceWith(new TextEncoder().encode("new"));
  f.client.call.mockRejectedValueOnce(error);
  link.resize(121, 41);
  await vi.advanceTimersByTimeAsync(1000);
  link.input("blocked");
  expect(next.write).toHaveBeenCalledOnce();
  expect(next.end).toHaveBeenCalledOnce();
  expect(f.states.at(-1)).toBe("lost");
  expect(f.dropped).toHaveBeenCalledTimes(2);
  expect(f.client.openStream).toHaveBeenCalledTimes(2);
  link.dispose();
});
test.each(["fin", "reconnect", "open", "dispose"])("late resize rejection after %s is ignored", async (boundary) => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  const resize = deferred<unknown>();
  f.client.call.mockReturnValueOnce(resize.promise);
  link.resize(100, 30);
  await vi.advanceTimersByTimeAsync(100);
  if (boundary === "fin") f.opened[0]!.handlers.onEnd();
  if (boundary === "reconnect") {
    f.state("reconnecting");
    f.state("ready");
  }
  if (boundary === "open") await link.open(100, 30);
  if (boundary === "dispose") link.dispose();
  await vi.advanceTimersByTimeAsync(100);
  const states = [...f.states];
  resize.reject(new RpcError("terminal.not_found"));
  await vi.advanceTimersByTimeAsync(1000);
  expect(f.states).toEqual(states);
  expect(f.opened).toHaveLength(boundary === "dispose" ? 1 : 2);
  link.input("new");
  if (boundary !== "dispose") expect(f.opened[1]!.stream.write).toHaveBeenCalledOnce();
  expect(f.dropped).not.toHaveBeenCalled();
  link.dispose();
});
test("an earlier resize rejection on the same stream still invalidates it after a later success", async () => {
  const f = fixture();
  const link = f.make();
  await link.open(80, 24);
  const first = deferred<unknown>();
  f.client.call.mockReturnValueOnce(first.promise);
  link.resize(100, 30);
  await vi.advanceTimersByTimeAsync(100);
  link.resize(120, 40);
  await vi.advanceTimersByTimeAsync(100);
  expect(f.client.call).toHaveBeenCalledTimes(2);
  link.resize(140, 50);
  first.reject(new RpcError("internal"));
  await flush();
  link.input("lost");
  expect(f.opened[0]!.stream.write).not.toHaveBeenCalled();
  f.client.openStream.mockRejectedValueOnce(new RpcError("terminal.not_found", { id: "t1" }));
  await vi.advanceTimersByTimeAsync(1000);
  expect(f.client.call).toHaveBeenCalledTimes(2);
  expect(f.client.openStream.mock.calls[1]?.[1]).toMatchObject({ cols: 140, rows: 50 });
  expect(f.states.at(-1)).toBe("ended");
  link.dispose();
});

function realClientFixture(earlyFin = false, readOnly = false) {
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

test("read-only actual dimensions are applied before early ANSI replay and ACK", async () => {
  const f = fixture();
  const order: string[] = [];
  f.sink.resize.mockImplementation(() => {
    order.push("size");
  });
  f.sink.write.mockImplementation((_bytes, done) => {
    order.push("write");
    done();
  });
  const ack = vi.fn(() => order.push("ack"));
  f.early((h) => h.onData(new Uint8Array([27, 91, 72]), ack));
  const link = f.make(true);
  await link.open(80, 24);
  expect(f.sink.resize).toHaveBeenCalledExactlyOnceWith(132, 43);
  expect(order).toEqual(["size", "write", "ack"]);
  link.dispose();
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
test("read-only grid callback disposal ignores early replay and closes the late handle", async () => {
  const f = fixture();
  const link = f.make(true);
  f.sink.resize.mockImplementation(() => link.dispose());
  f.early((h) => h.onData(new Uint8Array([65]), vi.fn()));
  await link.open(80, 24);
  expect(f.sink.write).not.toHaveBeenCalled();
  expect(f.opened[0]!.stream.end).toHaveBeenCalledOnce();
  expect(f.states).not.toContain("live");
});
