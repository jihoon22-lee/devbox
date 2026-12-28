import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { AgentDataProvider } from "../agents/AgentData";
import { AttentionBridge } from "../notifications/AttentionBridge";
import { useNotifications } from "../notifications/store";
import { ProjectWire } from "../projects/test-wire";
import { ActivityUplink } from "./uplink";

const invoke = vi.hoisted(() => vi.fn(async () => ({ runId: "test", events: [], dropped: 0, upto: 0 })));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));
vi.mock("../notifications/native", () => ({ nativeAttention: vi.fn(), nativeBadge: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  useNotifications.getState().clear();
});

test("the main window uses one storage listener for the tray and the notification center", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider startOnReady>
        <AttentionBridge />
        <ActivityUplink />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("activity.status")).toHaveLength(1));
  const listeners = (topic: string) => wire.sent.filter((msg) => msg.type === "subscribe" && msg.topic === topic);
  expect(listeners("activity.changed")).toHaveLength(1);
  const storage = listeners("activity.status_changed");
  expect(storage).toHaveLength(1);
  const healthy = { rev: "1", state: "ok", pending: 0, dropped: 0, lastError: null };
  await act(async () => wire.reply("activity.status", healthy));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("activity_tray", { storageFailed: false, pending: 0 }));
  const payload = { ...healthy, rev: "2", state: "storage_failed", pending: 3, lastError: "disk_full" };
  await act(async () => wire.deliver({ type: "event", subId: storage[0]!.id, rev: "2", payload }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("activity_tray", { storageFailed: true, pending: 3 }));
  expect(useNotifications.getState().items.filter((n) => n.title === "활동 기록 저장 중단")).toHaveLength(1);
  invoke.mockClear();
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("activity.status")).toHaveLength(2));
  expect(listeners("activity.status_changed")).toHaveLength(2);
  expect(listeners("activity.changed")).toHaveLength(2);
  await act(async () => wire.reply("activity.status", { ...healthy, rev: "3" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("activity_tray", { storageFailed: false, pending: 0 }));
  expect(useNotifications.getState().items.filter((n) => n.title === "활동 기록 저장 중단")).toHaveLength(1);
});
