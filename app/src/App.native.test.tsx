import { act, render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { version } from "../package.json";
import { App } from "./App";
import { useApiTabs } from "./features/tools/api/store";
import { editRequest } from "./features/tools/api/test-draft";
import { decodeFrame, jsonFrame } from "./rpc/frame";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invoke,
  Channel: class {
    onmessage = (_: ArrayBuffer) => {};
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));
vi.mock("./shell/Shell", () => ({ Shell: () => <p>연결된 앱 화면</p> }));
test("native StrictMode waits for Rust configuration and sends actual prod app Hello", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  const listeners = new Map<string, Set<(event: { payload: unknown }) => void>>();
  mocks.listen.mockImplementation(async (name, cb) => {
    const callbacks = listeners.get(name) ?? new Set();
    listeners.set(name, callbacks);
    callbacks.add(cb);
    return () => callbacks.delete(cb);
  });
  mocks.invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "gate_status") return { state: "connecting", instance: "prod", revision: "1" };
    if (cmd === "rpc_attach")
      return { attachmentId: args.attachmentId, bridgeId: "1", channelId: 1, state: "open", revision: "1" };
  });
  const view = render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
  try {
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("gate_status"));
    expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_attach")).toHaveLength(0);
    act(() =>
      listeners
        .get("devbox://gate")
        ?.forEach((cb) => cb({ payload: { state: "ready", instance: "prod", revision: "2" } })),
    );
    await screen.findByText("연결된 앱 화면");
    await waitFor(() => expect(mocks.invoke.mock.calls.filter((c) => c[0] === "rpc_send")).toHaveLength(1));
    const sent = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_send")?.[1];
    expect(JSON.parse(new TextDecoder().decode(decodeFrame(sent).body))).toEqual({
      type: "hello",
      version,
      protocol: 1,
      supportsLookup: true,
      client: "app",
      instance: "prod",
    });
    const attach = mocks.invoke.mock.calls.find((c) => c[0] === "rpc_attach")?.[1];
    const welcome = jsonFrame({ type: "welcome", version, protocol: 1, daemonId: "test-daemon" });
    new DataView(welcome.buffer).setUint32(5, 1, true);
    act(() => attach.onFrame.onmessage(welcome.buffer));
    act(() =>
      listeners
        .get("devbox://gate")
        ?.forEach((cb) => cb({ payload: { state: "bridgeFailed", instance: "prod", revision: "3" } })),
    );
    expect(screen.getByText("연결된 앱 화면")).toBeInTheDocument();
  } finally {
    view.unmount();
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  }
  expect(listeners.get("devbox://gate")?.size).toBe(0);
  expect(listeners.get("devbox://transport")?.size).toBe(0);
});

test("native_main_window_mounts_the_api_quit_prompt", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  const listeners = new Map<string, Set<(event: { payload: unknown }) => void>>();
  mocks.listen.mockReset().mockImplementation(async (name, cb) => {
    const callbacks = listeners.get(name) ?? new Set();
    listeners.set(name, callbacks);
    callbacks.add(cb);
    return () => callbacks.delete(cb);
  });
  mocks.invoke.mockReset().mockImplementation(async (cmd) => {
    if (cmd === "gate_status") return { state: "connecting", instance: "prod", revision: "1" };
    if (cmd === "quit_window_ready") return 42;
  });
  // A request tab that was never saved, in the same store the app's quit check reads.
  editRequest();
  const view = render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
  try {
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("quit_window_ready"));
    expect(screen.queryByRole("dialog")).toBeNull();
    act(() => listeners.get("devbox://prepare-quit")?.forEach((cb) => cb({ payload: 7 })));
    expect(screen.getByRole("dialog", { name: "저장하지 않은 API 변경이 있습니다" })).toBeInTheDocument();
  } finally {
    view.unmount();
    useApiTabs.getState().reset();
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  }
});

test("native main starts quit, tray and gate listeners in the initial task and waits for registration", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  const root = createRoot(document.createElement("div"));
  vi.doMock("react-dom/client", () => ({ createRoot: () => root }));
  vi.doMock("./shell/fileDrop", () => ({ refuseFileDrops: vi.fn() }));
  let beforeApp: string[] | undefined;
  vi.doMock("./App", () => {
    beforeApp = mocks.listen.mock.calls.map(([name]) => name);
    return { App };
  });
  const registrations = new Map<string, (() => void)[]>();
  mocks.listen.mockReset().mockImplementation(
    (name: string) =>
      new Promise<() => void>((resolve) => {
        const pending = registrations.get(name) ?? [];
        pending.push(() => resolve(() => {}));
        registrations.set(name, pending);
      }),
  );
  const registered = async (event: string) => {
    const pending = registrations.get(`devbox://${event}`) ?? [];
    expect(pending.length).toBeGreaterThan(0);
    await act(async () => {
      for (const resolve of pending) resolve();
    });
  };
  mocks.invoke.mockReset().mockImplementation(async (cmd) => {
    if (cmd === "gate_status") return { state: "connecting", instance: "prod", revision: "1" };
  });
  try {
    let started: string[] = [];
    await act(async () => {
      await import("./main");
      // Sample before act flushes deferred work. StrictMode may register twice.
      started = [...new Set(mocks.listen.mock.calls.map(([name]) => name))];
    });
    expect(beforeApp).toEqual(["devbox://gate"]);
    expect(started).toEqual(["devbox://gate", "devbox://prepare-quit", "devbox://palette"]);
    expect(registrations.get("devbox://gate")).toHaveLength(1);
    expect(mocks.invoke).not.toHaveBeenCalled();
    await registered("prepare-quit");
    await registered("palette");
    await registered("bottom-terminal");
    expect(mocks.invoke).not.toHaveBeenCalled();
    await registered("gate");
    expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["gate_status"]);
    await registered("cancel-quit");
    expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["gate_status", "quit_window_ready"]);
    await registered("quit");
    for (const command of ["quit_window_ready", "app_intents_ready", "gate_status"]) {
      expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === command)).toHaveLength(1);
    }
    expect(mocks.invoke).not.toHaveBeenCalledWith("rpc_attach", expect.anything());
  } finally {
    act(() => root.unmount());
    vi.doUnmock("./App");
    vi.doUnmock("react-dom/client");
    vi.doUnmock("./shell/fileDrop");
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  }
});

test("main adopts an already ready gate but attaches and sends Hello only after mounting", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  vi.resetModules();
  const releaseGate = vi.fn();
  mocks.listen.mockReset().mockImplementation(async (name) => (name === "devbox://gate" ? releaseGate : vi.fn()));
  mocks.invoke.mockReset().mockImplementation(async (cmd, args) => {
    if (cmd === "gate_status") return { state: "ready", instance: "prod", revision: "5" };
    if (cmd === "rpc_attach")
      return { attachmentId: args.attachmentId, bridgeId: "4", channelId: 2, state: "open", revision: "5" };
  });
  const calls = (name: string) => mocks.invoke.mock.calls.filter(([cmd]) => cmd === name);
  try {
    const { startup } = await import("./startup");
    await waitFor(() => expect(calls("gate_status")).toHaveLength(1));
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
    const view = render(
      <StrictMode>
        <App startup={startup} />
      </StrictMode>,
    );
    // The ready commit can mount the shell without another transport-loading render.
    // The listener still has to finish registering before native attachment.
    const shell = screen.getByText("연결된 앱 화면");
    expect(mocks.listen).toHaveBeenCalledWith("devbox://transport", expect.any(Function));
    expect(calls("rpc_attach")).toHaveLength(0);
    expect(calls("rpc_send")).toHaveLength(0);
    await waitFor(() => expect(calls("rpc_send")).toHaveLength(1));
    expect(calls("rpc_attach")).toHaveLength(1);
    expect(calls("gate_status")).toHaveLength(1);
    expect(mocks.listen.mock.calls.filter(([name]) => name === "devbox://gate")).toHaveLength(1);
    expect(JSON.parse(new TextDecoder().decode(decodeFrame(calls("rpc_send")[0]?.[1]).body))).toMatchObject({
      type: "hello",
      instance: "prod",
    });
    const gate = mocks.listen.mock.calls.find(([name]) => name === "devbox://gate")![1];
    await act(async () => gate({ payload: { state: "bridgeFailed", instance: "prod", revision: "6" } }));
    expect(screen.getByText("연결된 앱 화면")).toBe(shell);
    await act(async () => gate({ payload: { state: "ready", instance: "prod", revision: "7" } }));
    expect(screen.getByText("연결된 앱 화면")).toBe(shell);
    expect(calls("rpc_attach")).toHaveLength(1);
    expect(calls("rpc_send")).toHaveLength(1);
    const { attachmentId } = calls("rpc_attach")[0]![1];
    expect(calls("rpc_send")[0]?.[2]).toEqual({
      headers: { "x-devbox-attachment": attachmentId, "x-devbox-bridge": "4" },
    });
    view.unmount();
    await waitFor(() => expect(releaseGate).toHaveBeenCalledTimes(1));
    expect(calls("rpc_detach")).toEqual([["rpc_detach", { attachmentId }]]);
  } finally {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    vi.resetModules();
  }
});
