import type { EventTarget } from "@tauri-apps/api/event";
import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { createCaptureSession, guardCapture } from "../features/capture/CaptureSession";
import { NativeQuitPreparation } from "./NativeQuitPreparation";

const documents = vi.hoisted(() => ({
  prepareWindowClose: vi.fn(async () => true),
  abortWindowClose: vi.fn(),
  cancelWindowClose: vi.fn(),
}));
const api = vi.hoisted(() => vi.fn());
vi.mock("../features/documents/store", () => ({
  useDocuments: { subscribe: () => () => {}, getState: () => documents },
}));
vi.mock("../features/tools/api/quitGuard", () => ({ prepareApiQuit: api }));

const CAPTURE = "popout-capture-main";
const PREPARE = "devbox://prepare-quit";
const CANCEL = "devbox://cancel-quit";

function windows(label: string) {
  // Keep the installed Tauri JS listen() implementation. Its IPC mock doesn't implement
  // emit_to, so apply the native AnyLabel filter and match_any_or_filter to its targets.
  const listeners: { event: string; target: EventTarget; handler: number }[] = [];
  const callbacks: ((event: { payload: number }) => void)[] = [];
  const currentWindow = { label };
  let leases = 0;
  const invoke = vi.fn(async (command, args) => {
    if (command === "plugin:event|listen") {
      listeners.push(args);
      return args.handler;
    }
    if (command === "quit_window_ready") return ++leases;
    return true;
  });
  Object.assign(window, {
    __TAURI_INTERNALS__: {
      metadata: { currentWindow },
      transformCallback: (callback: (event: { payload: number }) => void) => callbacks.push(callback) - 1,
      invoke,
    },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: vi.fn() },
  });
  async function emit(event: string, payload: number, target?: string) {
    await act(async () => {
      for (const listener of listeners) {
        if (listener.event !== event) continue;
        const to = listener.target;
        if (target === undefined || to.kind === "Any" || ("label" in to && to.label === target)) {
          callbacks[listener.handler]?.({ payload });
        }
      }
    });
  }
  return { currentWindow, emit, ready: () => leases };
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  Reflect.deleteProperty(window, "__TAURI_EVENT_PLUGIN_INTERNALS__");
});

test.each(["main", "popout-note-owned", "popout-code-owned"])(
  "the capture-only stage cannot start %s approval or receive its rollback",
  async (label) => {
    const { currentWindow, emit, ready } = windows(label);
    render(<NativeQuitPreparation />);
    await waitFor(() => expect(ready()).toBe(1));
    currentWindow.label = CAPTURE;
    const session = createCaptureSession();
    const stop = guardCapture(session);
    try {
      await waitFor(() => expect(ready()).toBe(2));
      await emit(PREPARE, 7, CAPTURE);
      expect(session.getState().frozen).toBe(7);
      expect(api).not.toHaveBeenCalled();
      expect(documents.prepareWindowClose).not.toHaveBeenCalled();
      await emit(CANCEL, 6, label);
      expect(session.getState().frozen).toBe(7);

      await emit(PREPARE, 7, label);
      expect(api).toHaveBeenCalledTimes(label === "main" ? 1 : 0);
      expect(documents.prepareWindowClose).toHaveBeenCalledTimes(1);
      await emit(CANCEL, 7, CAPTURE);
      expect(session.getState().frozen).toBeNull();
      expect(documents.cancelWindowClose).not.toHaveBeenCalled();
      await emit(CANCEL, 7, label);
      expect(documents.cancelWindowClose).toHaveBeenCalledTimes(1);

      await emit(PREPARE, 8, label);
      expect(session.getState().frozen).toBeNull();
      await emit(PREPARE, 8, CAPTURE);
      expect(session.getState().frozen).toBe(8);
      await emit(CANCEL, 8, label);
      expect(documents.cancelWindowClose).toHaveBeenCalledTimes(2);
      expect(session.getState().frozen).toBe(8);
      await emit(CANCEL, 8, CAPTURE);
      await emit(PREPARE, 9, CAPTURE);
      await emit(PREPARE, 9, label);
      await emit(CANCEL, 9);
      expect(session.getState().frozen).toBeNull();
      expect(documents.cancelWindowClose).toHaveBeenCalledTimes(3);
    } finally {
      stop();
    }
  },
);
