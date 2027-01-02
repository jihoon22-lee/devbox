import { afterEach, expect, it, vi } from "vitest";
import { useToasts } from "../../../../../ui/Toast";
import { nativeWindow } from "./native";

const ipc = vi.hoisted(() => ({
  invoke: vi.fn(async (_method: string, _params: Record<string, unknown>) => {}),
  receive: (_message: unknown) => {},
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: ipc.invoke,
  Channel: class {
    constructor(fn: typeof ipc.receive) {
      ipc.receive = fn;
    }
  },
}));
vi.mock("./link", () => ({ supportsViews: () => true }));
afterEach(() => {
  vi.clearAllMocks();
  useToasts.setState({ items: [] });
});

it("returns cumulative acknowledgements and no native action selected by the remote payload", async () => {
  const port = nativeWindow();
  const onEvent = vi.fn();
  await port.open(onEvent);
  const key = ipc.invoke.mock.calls[0]![1].key;
  const json = JSON.stringify({ jsonrpc: "2.0", method: "ping", id: 1 });
  ipc.receive({ type: "message", sequence: 1, json });
  ipc.receive({ type: "message", sequence: 2, json });
  await vi.waitFor(() =>
    expect(ipc.invoke.mock.calls.at(-1)).toEqual(["mcp_window_action", { key, action: { type: "ack", sequence: 2 } }]),
  );
  expect(onEvent.mock.calls).toEqual([[{ type: "message", json }], [{ type: "message", json }]]);
  await port.action({ type: "close" });
  ipc.receive({ type: "message", sequence: 3, json });
  expect(onEvent).toHaveBeenCalledTimes(2);
  ipc.receive({ type: "cleanup", stopped: true, removed: false });
  expect(useToasts.getState().items.at(-1)?.title).toContain("임시 폴더");
  expect(ipc.invoke.mock.calls.at(-1)).toEqual(["mcp_window_action", { key, action: { type: "close" } }]);
});

it("a skipped sequence cannot acknowledge an unseen frame", async () => {
  const port = nativeWindow();
  const onEvent = vi.fn();
  await port.open(onEvent);
  ipc.receive({ type: "message", sequence: 2, json: "{}" });
  expect(onEvent).toHaveBeenCalledExactlyOnceWith({ type: "failed" });
  expect(ipc.invoke).toHaveBeenCalledTimes(1);
});
