import { afterEach, expect, test, vi } from "vitest";
import type { GateStatus } from "./shell/ConnectionGate";

const native = vi.hoisted(() => ({ listen: vi.fn(), invoke: vi.fn(), label: "main" }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: native.label }) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));

const status = (state: GateStatus["state"], revision: string) => ({ state, revision, instance: "prod" });
const notify = (state: GateStatus["state"], revision: string) =>
  native.listen.mock.calls[0]?.[1]({ payload: status(state, revision) });
const open = async (label = "main") => {
  native.label = label;
  if (label !== "browser") Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  return (await import("./startup")).startup;
};

afterEach(() => {
  window.dispatchEvent(new Event("pagehide"));
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  vi.resetAllMocks();
  vi.resetModules();
});

test.each(["browser", "popout-note-1", "popout-capture-main"])(
  "the first subscription is absent in %s",
  async (label) => {
    expect(await open(label)).toBeUndefined();
    expect(native.listen).not.toHaveBeenCalled();
    expect(native.invoke).not.toHaveBeenCalled();
  },
);

test("main adopts the latest state once across an immediate cleanup and remount", async () => {
  const stop = vi.fn();
  let registered!: () => void;
  native.listen.mockReturnValue(
    new Promise((resolve) => {
      registered = () => resolve(stop);
    }),
  );
  native.invoke.mockResolvedValue(status("ready", "3"));
  const adopt = await open();
  expect(native.listen).toHaveBeenCalledWith("devbox://gate", expect.any(Function));
  notify("ready", "2");
  notify("bridgeFailed", "4");
  expect(native.invoke).not.toHaveBeenCalled();
  registered();
  await vi.waitFor(() => expect(native.invoke).toHaveBeenCalledWith("gate_status"));
  const first = vi.fn();
  const second = vi.fn();
  const drop = adopt?.(first);
  expect(first).toHaveBeenCalledExactlyOnceWith(status("bridgeFailed", "4"));
  drop?.();
  const finish = adopt?.(second);
  await Promise.resolve();
  expect(stop).not.toHaveBeenCalled();
  expect(second).toHaveBeenCalledExactlyOnceWith(status("bridgeFailed", "4"));
  notify("ready", "3");
  notify("ready", "not-a-revision");
  expect(second).toHaveBeenCalledTimes(1);
  notify("ready", "5");
  expect(second).toHaveBeenLastCalledWith(status("ready", "5"));
  expect(first).toHaveBeenCalledTimes(1);
  finish?.();
  await Promise.resolve();
  expect(stop).toHaveBeenCalledTimes(1);
  expect(adopt?.(vi.fn())).toBeUndefined();
  expect(native.listen).toHaveBeenCalledTimes(1);
  expect(native.invoke).toHaveBeenCalledTimes(1);
});

test("leaving before the shell mounts releases a late registration without requesting state", async () => {
  const stop = vi.fn();
  let registered!: () => void;
  native.listen.mockReturnValue(
    new Promise((resolve) => {
      registered = () => resolve(stop);
    }),
  );
  const adopt = await open();
  window.dispatchEvent(new Event("pagehide"));
  registered();
  await vi.waitFor(() => expect(stop).toHaveBeenCalledTimes(1));
  expect(adopt?.(vi.fn())).toBeUndefined();
  expect(native.invoke).not.toHaveBeenCalled();
});

test("a failed registration is reported even if a ready event came before its rejection", async () => {
  let refuse!: () => void;
  native.listen.mockReturnValue(
    new Promise((_, reject) => {
      refuse = () => reject(new Error("offline"));
    }),
  );
  const adopt = await open();
  notify("ready", "5");
  refuse();
  const receive = vi.fn();
  const finish = adopt?.(receive);
  await vi.waitFor(() => expect(receive).toHaveBeenCalledExactlyOnceWith(null));
  expect(native.invoke).not.toHaveBeenCalled();
  finish?.();
});
