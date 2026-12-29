import { onlineManager, useQueryClient } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { type ReactNode, StrictMode } from "react";
import { RpcClient, RpcError, type Transport, type TransportState } from "./client";
import { useConnection } from "./connection";
import { decodeFrame, jsonFrame } from "./frame";
import { confirmPolicy, useRpcMutation, useRpcQuery, useTopicInvalidation } from "./query";
import { RpcProvider } from "./RpcProvider";

class Wire implements Transport {
  sent: Record<string, unknown>[] = [];
  frames = new Set<(frame: Uint8Array) => void>();
  states = new Set<(state: TransportState) => void>();
  connect = vi.fn(() => this.emit("open"));
  close = vi.fn(() => this.emit("closed"));
  send(frame: Uint8Array) {
    this.sent.push(JSON.parse(new TextDecoder().decode(decodeFrame(frame).body)));
  }
  onFrame(cb: (frame: Uint8Array) => void) {
    this.frames.add(cb);
    return () => {
      this.frames.delete(cb);
    };
  }
  onState(cb: (state: TransportState) => void) {
    this.states.add(cb);
    return () => {
      this.states.delete(cb);
    };
  }
  emit(state: TransportState) {
    for (const cb of this.states) cb(state);
  }
  deliver(msg: unknown) {
    for (const cb of this.frames) cb(jsonFrame(msg));
  }
  welcome(daemonId = "one", supportsLookup = true) {
    const capabilities = supportsLookup ? { supportsLookup } : {};
    this.deliver({ type: "welcome", protocol: 1, version: "1.0.0-dev", daemonId, ...capabilities });
  }
  requests(method = "projects.list") {
    return this.sent.filter((m) => m.method === method);
  }
  request(method = "projects.list", index = 0) {
    const request = this.requests(method).at(index);
    if (!request) throw new Error(`Missing ${method} request at index ${index}`);
    return request;
  }
  ack() {
    const sub = this.sent.filter((m) => m.type === "subscribe").at(-1)!;
    this.deliver({ type: "subscribed", id: sub.id, subId: 7, rev: "1" });
  }
  reply(id: unknown, result: unknown) {
    this.deliver({ type: "response", id, result });
  }
}
function setup(enabled = true) {
  const wire = new Wire();
  const client = new RpcClient(wire, { version: "1.0.0-dev", instance: "integration", client: "test" });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <StrictMode>
      <RpcProvider client={client}>{children}</RpcProvider>
    </StrictMode>
  );
  const hook = renderHook(
    ({ enabled }) => {
      const list = useRpcQuery("projects.list", {}, { enabled });
      const ping = useRpcQuery("system.ping", {});
      const qc = useQueryClient();
      useTopicInvalidation("projects.changed", [["projects.list", {}]]);
      return { list, ping, qc, connection: useConnection() };
    },
    { wrapper, initialProps: { enabled } },
  );
  return { wire, client, ...hook };
}
async function ready(wire: Wire) {
  await act(async () => {
    wire.welcome();
    wire.ack();
  });
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
}
async function respond(wire: Wire, rev: string) {
  await act(async () => wire.reply(wire.request("projects.list", -1).id, { rev, items: [] }));
}

test("ready and options gate queries; reconnect waits for ACK and refetches all active queries once", async () => {
  const { wire, result, rerender, unmount } = setup();
  expect(wire.requests()).toHaveLength(0);
  await ready(wire);
  await respond(wire, "8");
  await act(async () =>
    wire.reply(wire.request("system.ping").id, { daemonId: "one", version: "1.0.0-dev", uptimeMs: 1 }),
  );
  await waitFor(() => expect(result.current.list.data?.rev).toBe("8"));
  result.current.qc.setQueryData(["inactive"], { rev: "2" });
  await act(async () => wire.emit("closed"));
  expect(result.current.list.data?.rev).toBe("8");
  await act(async () => {
    wire.emit("open");
    wire.welcome();
  });
  expect(wire.requests()).toHaveLength(1);
  await act(async () => wire.ack());
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  expect(wire.requests("system.ping")).toHaveLength(2);
  expect(result.current.qc.getQueryState(["inactive"])?.isInvalidated).toBe(true);
  await respond(wire, "9");
  rerender({ enabled: false });
  await act(async () => wire.deliver({ type: "resync", subId: 7 }));
  expect(wire.requests()).toHaveLength(2);
  unmount();
  expect(wire.frames.size).toBe(0);
  expect(wire.states.size).toBe(0);
});

test("newer event during initial request replaces it; late response cannot undo a newer cache", async () => {
  const { wire, result } = setup();
  await ready(wire);
  const old = wire.request().id;
  await act(async () => wire.deliver({ type: "event", subId: 7, rev: "12", payload: { rev: "12" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  await act(async () => wire.reply(old, { rev: "1", items: [] }));
  await respond(wire, "12");
  await waitFor(() => expect(result.current.list.data?.rev).toBe("12"));
  await act(async () => wire.deliver({ type: "event", subId: 7, rev: "13", payload: { rev: "13" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(3));
  await act(async () => result.current.qc.setQueryData(["projects.list", {}], { rev: "15", items: [] }));
  await respond(wire, "13");
  await waitFor(() => expect(result.current.list.fetchStatus).toBe("idle"));
  expect(result.current.list.data?.rev).toBe("15");
  await act(async () => wire.deliver({ type: "event", subId: 7, rev: "15", payload: { rev: "15" } }));
  expect(wire.requests()).toHaveLength(3);
});

test("daemon reset clears inactive and mutation cache and mounted observers reattach", async () => {
  const { wire, result } = setup();
  await ready(wire);
  await respond(wire, "90");
  await waitFor(() => expect(result.current.list.data?.rev).toBe("90"));
  result.current.qc.setQueryData(["inactive"], "old");
  result.current.qc.getMutationCache().build(result.current.qc, { mutationKey: ["old"] });
  await act(async () => wire.emit("closed"));
  await act(async () => {
    wire.emit("open");
    wire.welcome("two");
  });
  expect(result.current.qc.getQueryData(["inactive"])).toBeUndefined();
  expect(result.current.qc.getMutationCache().getAll()).toHaveLength(0);
  expect(result.current.list.data).toBeUndefined();
  await act(async () => wire.ack());
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  await respond(wire, "1");
  await waitFor(() => expect(result.current.list.data?.rev).toBe("1"));
  await act(async () => wire.deliver({ type: "event", subId: 7, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(3));
  await respond(wire, "2");
  await waitFor(() => expect(result.current.list.data?.rev).toBe("2"));
});

test("mutation invocations have distinct IDs, never retry, and expose generated confirmation policy", async () => {
  const wire = new Wire();
  const client = new RpcClient(wire, { version: "1.0.0-dev", instance: "mutations", client: "test" });
  const wrapper = ({ children }: { children: ReactNode }) => <RpcProvider client={client}>{children}</RpcProvider>;
  const { result } = renderHook(() => useRpcMutation("projects.add"), { wrapper });
  await act(async () => wire.welcome());
  act(() => result.current.mutate({ path: "/owned-fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  const first = wire.request("projects.add");
  await act(async () => wire.deliver({ type: "response", id: first.id, error: { code: "internal" } }));
  await waitFor(() => expect(result.current.isError).toBe(true));
  expect(wire.requests("projects.add")).toHaveLength(1);
  act(() => result.current.mutate({ path: "/owned-fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  expect(first.clientRequestId).toEqual(expect.any(String));
  expect(wire.request("projects.add", 1).clientRequestId).not.toBe(first.clientRequestId);
  expect(confirmPolicy("projects.remove")).toBe("always");
  expect(confirmPolicy("projects.add")).toBe("none");
});

test("explicitly disabled queries stay disabled after initial ACK and reconnect", async () => {
  const { wire, result } = setup(false);
  await act(async () => {
    wire.welcome();
    wire.ack();
  });
  expect(wire.requests()).toHaveLength(0);
  await waitFor(() => expect(wire.requests("system.ping")).toHaveLength(1));
  await act(async () => wire.emit("closed"));
  await act(async () => {
    wire.emit("open");
    wire.welcome();
    wire.ack();
  });
  expect(wire.requests()).toHaveLength(0);
  expect(result.current.connection.state).toBe("ready");
  expect(result.current.connection.daemonVersion).toBe("1.0.0-dev");
  expect(result.current.connection.lastReadyMs).toEqual(expect.any(Number));
});

test("old pending response cannot repopulate a new daemon cache", async () => {
  const { wire, result } = setup();
  await ready(wire);
  const oldId = wire.request().id;
  await act(async () => wire.emit("closed"));
  await act(async () => {
    wire.emit("open");
    wire.welcome("two");
    wire.ack();
  });
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  await act(async () => wire.reply(oldId, { rev: "999", items: [] }));
  expect(result.current.list.data).toBeUndefined();
  await respond(wire, "1");
  await waitFor(() => expect(result.current.list.data?.rev).toBe("1"));
});

test("changing clients disposes old transport and starts a fresh query session", async () => {
  const first = new Wire(),
    second = new Wire();
  const makeClient = (wire: Wire) => new RpcClient(wire, { version: "1.0.0-dev", instance: "swap", client: "test" });
  let current = makeClient(first);
  const wrapper = ({ children }: { children: ReactNode }) => (
    <StrictMode>
      <RpcProvider client={current}>{children}</RpcProvider>
    </StrictMode>
  );
  const { result, rerender, unmount } = renderHook(() => useRpcQuery("projects.list", {}), { wrapper });
  await act(async () => first.welcome());
  await waitFor(() => expect(first.requests()).toHaveLength(1));
  await respond(first, "9");
  await waitFor(() => expect(result.current.data?.rev).toBe("9"));
  current = makeClient(second);
  rerender();
  expect(first.frames.size).toBe(0);
  expect(first.states.size).toBe(0);
  expect(second.frames.size).toBe(1);
  expect(result.current.data).toBeUndefined();
  await act(async () => second.welcome("two"));
  await waitFor(() => expect(second.requests()).toHaveLength(1));
  await respond(second, "1");
  await waitFor(() => expect(result.current.data?.rev).toBe("1"));
  unmount();
  expect(second.frames.size).toBe(0);
});

test("cancelling a refetch preserves a newer manual cache update through events and disconnect", async () => {
  const { wire, result } = setup();
  await ready(wire);
  await respond(wire, "10");
  await waitFor(() => expect(result.current.list.data?.rev).toBe("10"));
  await act(async () => wire.deliver({ type: "event", subId: 7, rev: "11", payload: { rev: "11" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  await act(async () => result.current.qc.setQueryData(["projects.list", {}], { rev: "12", items: [] }));
  await act(async () => wire.deliver({ type: "event", subId: 7, rev: "13", payload: { rev: "13" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(3));
  expect(result.current.list.data?.rev).toBe("12");
  await act(async () => wire.emit("closed"));
  await waitFor(() => expect(result.current.list.fetchStatus).toBe("idle"));
  expect(result.current.list.data?.rev).toBe("12");
  expect(result.current.list.isError).toBe(false);
});

function mutationSetup() {
  const wire = new Wire();
  const client = new RpcClient(wire, { version: "1.0.0-dev", instance: "retry", client: "test" });
  const wrapper = ({ children }: { children: ReactNode }) => <RpcProvider client={client}>{children}</RpcProvider>;
  const hook = renderHook(() => useRpcMutation("projects.add"), { wrapper });
  return { wire, client, wrapper, ...hook };
}
async function reconnectMutation(wire: Wire, daemonId = "one") {
  await act(async () => {
    wire.emit("open");
    wire.welcome(daemonId);
  });
}

test("lost mutation response retains its ID for manual retry only until an authoritative result", async () => {
  const { wire, result } = mutationSetup();
  await act(async () => wire.welcome());
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  const first = wire.request("projects.add");
  await act(async () => wire.emit("closed"));
  await waitFor(() => expect(result.current.error?.code).toBe("connection_lost"));
  await reconnectMutation(wire);
  expect(wire.requests("projects.add")).toHaveLength(1);
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  expect(wire.request("projects.add", 1).clientRequestId).toBe(first.clientRequestId);
  expect(wire.request("projects.add", 1).type).toBe("lookup");
  await act(async () => wire.reply(wire.request("projects.add", 1).id, { id: "created" }));
  await waitFor(() => expect(result.current.isSuccess).toBe(true));
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(3));
  expect(wire.request("projects.add", 2).clientRequestId).not.toBe(first.clientRequestId);
});

test.each(["params", "reset"])("%s starts a new intent after an ambiguous result", async (change) => {
  const { wire, result } = mutationSetup();
  await act(async () => wire.welcome());
  const params = { path: "/fixture" };
  act(() => result.current.mutate(params));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  const first = wire.request("projects.add");
  await act(async () => wire.emit("closed"));
  await waitFor(() => expect(result.current.isError).toBe(true));
  if (change === "params") params.path = "/other";
  if (change === "reset") act(() => result.current.reset());
  await reconnectMutation(wire);
  act(() => result.current.mutate(params));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  expect(wire.request("projects.add", 1).clientRequestId).not.toBe(first.clientRequestId);
});

test("older concurrent failure cannot replace the latest unresolved mutation identity", async () => {
  const { wire, result } = mutationSetup();
  await act(async () => wire.welcome());
  act(() => result.current.mutate({ path: "/older" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  act(() => result.current.mutate({ path: "/latest" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  const latest = wire.request("projects.add", 1);
  await act(async () => wire.emit("closed"));
  await waitFor(() => expect(result.current.isError).toBe(true));
  await reconnectMutation(wire);
  act(() => result.current.mutate({ path: "/latest" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(3));
  expect(wire.request("projects.add", 2).clientRequestId).toBe(latest.clientRequestId);
});

test("known error after retry clears the ambiguous identity", async () => {
  const { wire, result } = mutationSetup();
  await act(async () => wire.welcome());
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  const first = wire.request("projects.add");
  await act(async () => wire.emit("closed"));
  await waitFor(() => expect(result.current.isError).toBe(true));
  await reconnectMutation(wire);
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  expect(wire.request("projects.add", 1).clientRequestId).toBe(first.clientRequestId);
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("projects.add", 1).id, error: { code: "internal" } }),
  );
  await waitFor(() => expect(result.current.error?.code).toBe("internal"));
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(3));
  expect(wire.request("projects.add", 2).clientRequestId).not.toBe(first.clientRequestId);
});

test.each(["success", "reset"])("a late older failure cannot resurrect an identity after %s", async (boundary) => {
  const { wire, client, result } = mutationSetup();
  await act(async () => wire.welcome());
  let rejectOlder!: (error: RpcError) => void;
  const call = vi.spyOn(client, "call").mockImplementationOnce(
    () =>
      new Promise((_, reject) => {
        rejectOlder = reject;
      }),
  );
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(call).toHaveBeenCalledOnce());
  const olderId = call.mock.calls[0]![2]?.clientRequestId;
  if (boundary === "success") {
    act(() => result.current.mutate({ path: "/fixture" }));
    await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
    await act(async () => wire.reply(wire.request("projects.add").id, { id: "newer" }));
    await waitFor(() => expect(result.current.isSuccess).toBe(true));
  } else act(() => result.current.reset());
  await act(async () => rejectOlder(new RpcError("connection_lost")));
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(boundary === "success" ? 2 : 1));
  expect(wire.request("projects.add", -1).clientRequestId).not.toBe(olderId);
});

test("unmount and reopen starts a new mutation intent", async () => {
  const { wire, result, wrapper, unmount } = mutationSetup();
  await act(async () => wire.welcome());
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  const first = wire.request("projects.add");
  await act(async () => wire.emit("closed"));
  await waitFor(() => expect(result.current.isError).toBe(true));
  unmount();
  const reopened = renderHook(() => useRpcMutation("projects.add"), { wrapper });
  await act(async () => wire.welcome());
  act(() => reopened.result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  expect(wire.request("projects.add", 1).clientRequestId).not.toBe(first.clientRequestId);
});

test("retry sends identical JSON despite reordered fields and caller-owned object mutation", async () => {
  const { wire, result } = mutationSetup();
  await act(async () => wire.welcome());
  // Additional fields exercise the generic JSON contract through this fake wire.
  const params = { path: "/fixture", extra: { z: 1, a: 2 } };
  act(() => {
    result.current.mutate(params);
    params.path = "/changed-before-start";
    params.extra.z = 9;
  });
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  const first = wire.request("projects.add");
  expect(first.params).toEqual({ path: "/fixture", extra: { z: 1, a: 2 } });
  await act(async () => wire.emit("closed"));
  await waitFor(() => expect(result.current.isError).toBe(true));
  await reconnectMutation(wire);
  const reordered = { extra: { a: 2, z: 1 }, path: "/fixture" };
  act(() => result.current.mutate(reordered));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  const retry = wire.request("projects.add", 1);
  expect(retry.clientRequestId).toBe(first.clientRequestId);
  expect(JSON.stringify(retry.params)).toBe(JSON.stringify(first.params));
});

test("synchronous reset fences a mutation that has not started yet", async () => {
  const { wire, result } = mutationSetup();
  await act(async () => wire.welcome());
  act(() => {
    result.current.mutate({ path: "/fixture" });
    result.current.reset();
  });
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  const first = wire.request("projects.add");
  await act(async () => wire.emit("closed"));
  await reconnectMutation(wire);
  act(() => result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(2));
  expect(wire.request("projects.add", 1).clientRequestId).not.toBe(first.clientRequestId);
});

test("mutateAsync preserves rejection identity and passes immutable parameter snapshots to callbacks", async () => {
  const { wire, client, result } = mutationSetup();
  await act(async () => wire.welcome());
  const error = new RpcError("connection_lost");
  const call = vi.spyOn(client, "call").mockRejectedValueOnce(error);
  const onError = vi.fn();
  const params = { path: "/fixture" };
  await act(async () => {
    const promise = result.current.mutateAsync(params, { onError });
    params.path = "/changed";
    await expect(promise).rejects.toBe(error);
  });
  expect(call.mock.calls[0]![1]).toEqual({ path: "/fixture" });
  expect(onError.mock.calls[0]![0]).toBe(error);
  expect(onError.mock.calls[0]![1]).toEqual({ path: "/fixture" });
});

test("unmount before mutation startup cannot restore the abandoned intent on remount", async () => {
  const { wire, client, result, wrapper, unmount } = mutationSetup();
  await act(async () => wire.welcome());
  const call = vi.spyOn(client, "call");
  act(() => {
    result.current.mutate({ path: "/fixture" });
    unmount();
  });
  await waitFor(() => expect(call).toHaveBeenCalledOnce());
  expect(wire.requests("projects.add")).toHaveLength(0);
  const abandonedId = call.mock.calls[0]![2]?.clientRequestId;
  const reopened = renderHook(() => useRpcMutation("projects.add"), { wrapper });
  await act(async () => wire.welcome());
  act(() => reopened.result.current.mutate({ path: "/fixture" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  expect(wire.request("projects.add").clientRequestId).not.toBe(abandonedId);
});

test("browser offline does not pause a ready local RPC query", async () => {
  onlineManager.setOnline(false);
  const { wire, result, unmount } = setup();
  try {
    expect(wire.requests()).toHaveLength(0);
    await ready(wire);
    await respond(wire, "1");
    await waitFor(() => expect(result.current.list.isSuccess).toBe(true));
    expect(result.current.list.fetchStatus).toBe("idle");
  } finally {
    unmount();
    onlineManager.setOnline(true);
  }
});

test.each([true, false])("browser offline mutation executes against current RPC readiness (%s)", async (connected) => {
  onlineManager.setOnline(false);
  const { wire, result, unmount } = mutationSetup();
  try {
    await act(async () => wire.welcome());
    if (!connected) await act(async () => wire.emit("closed"));
    act(() => result.current.mutate({ path: "/fixture" }));
    if (connected) {
      await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
      await act(async () => wire.reply(wire.request("projects.add").id, { id: "created" }));
      await waitFor(() => expect(result.current.isSuccess).toBe(true));
    } else {
      await waitFor(() => expect(result.current.error?.code).toBe("connection_lost"));
      expect(wire.requests("projects.add")).toHaveLength(0);
    }
    expect(result.current.isPaused).toBe(false);
    act(() => result.current.reset());
    if (!connected) await reconnectMutation(wire);
    await act(async () => onlineManager.setOnline(true));
    expect(wire.requests("projects.add")).toHaveLength(connected ? 1 : 0);
  } finally {
    unmount();
    onlineManager.setOnline(true);
  }
});

test.each(["expired", "restarted", "legacy", "result_unknown"])(
  "an uncertain result (%s) refreshes state before any new intent",
  async (mode) => {
    const wire = new Wire();
    const client = new RpcClient(wire, { version: "1.0.0-dev", instance: "retry", client: "test" });
    const wrapper = ({ children }: { children: ReactNode }) => <RpcProvider client={client}>{children}</RpcProvider>;
    const { result } = renderHook(
      () => {
        useRpcQuery("projects.list", {});
        return useRpcMutation("projects.add");
      },
      { wrapper },
    );
    const params = { path: "/owned" };
    const now = vi.spyOn(Date, "now").mockReturnValue(1000);
    try {
      await act(async () => wire.welcome());
      await respond(wire, "1");
      await act(async () => result.current.mutate(params));
      const first = wire.request("projects.add");
      if (mode === "result_unknown") {
        await act(async () => wire.deliver({ type: "response", id: first.id, error: { code: "result_unknown" } }));
      } else {
        await act(async () => wire.emit("closed"));
        await waitFor(() => expect(result.current.error?.code).toBe("connection_lost"));
        await act(async () => {
          wire.emit("open");
          wire.welcome(mode === "restarted" ? "two" : "one", mode !== "legacy");
        });
        await respond(wire, "2");
        now.mockReturnValue(mode === "expired" ? 601000 : 1001);
        await act(async () => result.current.mutate(params));
      }
      expect(wire.requests("projects.add")).toHaveLength(1);
      await waitFor(() => expect(result.current.error?.code).toBe("result_unknown"));
      expect(wire.requests()).toHaveLength(mode === "result_unknown" ? 2 : 3);
      expect(result.current.variables).toEqual(params);
      await respond(wire, "3");
      expect(wire.requests("projects.add")).toHaveLength(1);
      act(() => result.current.reset());
      await act(async () => result.current.mutate(params));
      expect(wire.request("projects.add", 1).clientRequestId).not.toBe(first.clientRequestId);
    } finally {
      now.mockRestore();
    }
  },
);

test("concurrent lookups after loss keep one request and its original deadline", async () => {
  const { wire, result } = mutationSetup();
  const params = { path: "/fixture" };
  const now = vi.spyOn(Date, "now").mockReturnValue(1);
  try {
    await act(async () => wire.welcome());
    await act(async () => result.current.mutate(params));
    const first = wire.request("projects.add");
    await act(async () => wire.emit("closed"));
    await reconnectMutation(wire);
    now.mockReturnValue(600000);
    await act(async () => {
      result.current.mutate(params);
      result.current.mutate(params);
    });
    expect(wire.requests("projects.add")).toHaveLength(3);
    for (const request of wire.requests("projects.add").slice(1)) {
      expect(request).toMatchObject({ clientRequestId: first.clientRequestId, type: "lookup" });
    }
    await act(async () => wire.emit("closed"));
    await reconnectMutation(wire);
    now.mockReturnValue(600001);
    await act(async () => result.current.mutate(params));
    await waitFor(() => expect(result.current.error?.code).toBe("result_unknown"));
    expect(wire.requests("projects.add")).toHaveLength(3);
  } finally {
    now.mockRestore();
  }
});

test("a daemon change before a scheduled mutation prevents the first send", async () => {
  const { wire, result, client } = mutationSetup();
  await act(async () => wire.welcome());
  await act(async () => {
    result.current.mutate({ path: "/fixture" });
    client.daemonId = "new";
  });
  expect(wire.requests("projects.add")).toHaveLength(0);
  await waitFor(() => expect(result.current.error?.code).toBe("cancelled"));
});
