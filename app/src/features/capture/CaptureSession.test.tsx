import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { NotesWire } from "../notes/test-wire";
import { createCaptureSession, guardCapture, NativeCaptureSession } from "./CaptureSession";
import { CaptureWindow } from "./CaptureWindow";
import { type CaptureDraft, DRAFT_KEY } from "./capture";

const native = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  ready: vi.fn(),
  report: vi.fn(),
  ack: vi.fn(),
  label: "popout-capture-main",
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ label: native.label, onFocusChanged: async () => () => {} }),
}));

const events = new Map<string, (event: { payload: number }) => void>();
const prepare = (payload: number) => events.get("devbox://prepare-quit")?.({ payload });
const cancel = (payload: number) => events.get("devbox://cancel-quit")?.({ payload });
const empty: CaptureDraft = { lease: 42, revision: 0, hasDraft: false };
beforeEach(() => {
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  native.label = "popout-capture-main";
  native.ready.mockReset().mockResolvedValue(42);
  native.report.mockReset().mockResolvedValue(true);
  native.ack.mockReset().mockImplementation(async ({ safe }) => safe);
  native.listen.mockReset().mockImplementation(async (name, callback) => {
    events.set(name, callback);
    return () => {
      if (events.get(name) === callback) events.delete(name);
    };
  });
  native.invoke.mockReset().mockImplementation(async (name, args) => {
    if (name === "quit_window_ready") return native.ready();
    if (name === "capture_draft") return native.report(args);
    if (name === "quit_prepared") return native.ack(args);
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  sessionStorage.clear();
  events.clear();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
});

function capture(wire = new NotesWire()) {
  return (
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>
  );
}
async function mounted(wire?: NotesWire) {
  render(<NativeCaptureSession>{capture(wire)}</NativeCaptureSession>);
  await waitFor(() => expect(native.report).toHaveBeenCalledTimes(1));
  return screen.getByRole("textbox") as HTMLTextAreaElement;
}

test("a capture shown before mount accepts the first character before the first frame", async () => {
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  render(<NativeCaptureSession>{capture()}</NativeCaptureSession>);
  const box = screen.getByRole("textbox");
  expect(box).toHaveFocus();
  fireEvent.input(box, { target: { value: "가" } });
  expect(sessionStorage.getItem(DRAFT_KEY)).toBe("가");
  expect(native.invoke).not.toHaveBeenCalledWith("capture_ready");
  await act(async () => vi.advanceTimersByTimeAsync(48));
  expect(native.invoke).toHaveBeenCalledWith("capture_ready");
});

test("a preloaded window waits for focus and a hidden window ignores a late show", async () => {
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
  const focused = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  render(<NativeCaptureSession>{capture()}</NativeCaptureSession>);
  const box = screen.getByRole("textbox");
  await act(async () => vi.advanceTimersByTimeAsync(48));
  expect(box).not.toHaveFocus();
  expect(native.invoke).not.toHaveBeenCalledWith("capture_ready");
  focused.mockReturnValue(true);
  fireEvent(window, new Event("focus"));
  expect(box).toHaveFocus();
  visibility.mockReturnValue("hidden");
  box.blur();
  events.get("capture://show")?.({ payload: 0 });
  await act(async () => vi.advanceTimersByTimeAsync(48));
  expect(box).not.toHaveFocus();
  expect(native.invoke).not.toHaveBeenCalledWith("capture_ready");
});

test("a rejected first draft report does not silence the next 99 edits", async () => {
  const box = await mounted();
  native.report.mockRejectedValueOnce(new Error("owned failure"));
  fireEvent.change(box, { target: { value: "a" } });
  await act(async () => {});
  for (let n = 2; n <= 100; n++) fireEvent.change(box, { target: { value: "a".repeat(n) } });
  expect(native.report.mock.calls).toEqual([
    [empty],
    ...Array.from({ length: 100 }, (_, i) => [{ lease: 42, revision: i + 1, hasDraft: true }]),
  ]);
  fireEvent.change(box, { target: { value: " \n " } });
  expect(native.report).toHaveBeenLastCalledWith({ ...empty, revision: 101 });
});

test("registration waits for both listeners and reports the latest edit even after a storage failure", async () => {
  let resume!: (lease: number) => void;
  native.ready.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resume = resolve;
      }),
  );
  render(<NativeCaptureSession>{capture()}</NativeCaptureSession>);
  await waitFor(() => expect(native.ready).toHaveBeenCalledTimes(1));
  expect(events.has("devbox://prepare-quit")).toBe(true);
  expect(events.has("devbox://cancel-quit")).toBe(true);
  const box = screen.getByRole("textbox");
  fireEvent.change(box, { target: { value: "first" } });
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("quota");
  });
  fireEvent.change(box, { target: { value: "kept only in memory" } });
  expect(native.report).not.toHaveBeenCalled();
  await act(async () => resume(42));
  expect(native.report.mock.calls).toEqual([[{ lease: 42, revision: 2, hasDraft: true }]]);
  expect(box).toHaveValue("kept only in memory");
  expect(screen.getByRole("alert")).toHaveTextContent("보관하지 못했습니다");
});

test("an idle initial failed report retries and a delayed failure cannot replay an older revision", async () => {
  vi.useFakeTimers();
  native.report.mockRejectedValueOnce(new Error("owned failure"));
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    await vi.advanceTimersByTimeAsync(1000);
    expect(native.report.mock.calls).toEqual([[empty], [empty]]);
    let fail!: () => void;
    native.report.mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          fail = () => reject(new Error("old"));
        }),
    );
    session.getState().change("first");
    session.getState().change("second");
    fail();
    await vi.advanceTimersByTimeAsync(2000);
    expect(native.report).toHaveBeenCalledTimes(4);
    expect(native.report).toHaveBeenLastCalledWith({ lease: 42, revision: 2, hasDraft: true });
  } finally {
    stop();
  }
});

test("a hidden preloaded draft freezes before the connection gate opens and remains frozen through reconnect", async () => {
  sessionStorage.setItem(DRAFT_KEY, "owned draft");
  const view = render(
    <StrictMode>
      <NativeCaptureSession>{null}</NativeCaptureSession>
    </StrictMode>,
  );
  await waitFor(() => expect(native.report.mock.calls).toEqual([[{ ...empty, hasDraft: true }]]));
  await act(async () => prepare(80));
  expect(native.ack).toHaveBeenCalledWith({ lease: 42, round: 80, safe: true, capture: { ...empty, hasDraft: true } });
  view.rerender(
    <StrictMode>
      <NativeCaptureSession>{capture()}</NativeCaptureSession>
    </StrictMode>,
  );
  expect(screen.getByRole("textbox")).toBeDisabled();
  expect(screen.getByRole("textbox")).toHaveValue("owned draft");
  act(() => cancel(79));
  expect(screen.getByRole("textbox")).toBeDisabled();
  act(() => cancel(80));
  expect(screen.getByRole("textbox")).toBeEnabled();
  await act(async () => prepare(80));
  expect(screen.getByRole("textbox")).toBeEnabled();
  expect(native.ack).toHaveBeenCalledTimes(1);
  view.unmount();
  expect(native.invoke).toHaveBeenCalledWith("quit_window_not_ready", { lease: 42 });
});

test("a frozen editor cannot submit or hide, and only the matching cancellation unlocks it", async () => {
  const wire = new NotesWire();
  const box = await mounted(wire);
  fireEvent.change(box, { target: { value: "fixture" } });
  let disabledAtAck = false;
  native.ack.mockImplementationOnce(async () => {
    disabledAtAck = box.disabled;
    return true;
  });
  await act(async () => prepare(7));
  expect(disabledAtAck).toBe(true);
  expect(screen.getByRole("button", { name: "저장" })).toBeDisabled();
  fireEvent.keyDown(box, { key: "Escape" });
  fireEvent.keyDown(box, { key: "Enter" });
  expect(wire.requests("notes.append")).toHaveLength(0);
  expect(native.invoke).not.toHaveBeenCalledWith("capture_hide");
  act(() => cancel(7));
  fireEvent.keyDown(box, { key: "Escape" });
  expect(native.invoke).toHaveBeenCalledWith("capture_hide");
  expect(sessionStorage.getItem(DRAFT_KEY)).toBe("fixture");
});

test("a failed final report blocks approval, then a fresh round can freeze and confirm", async () => {
  const box = await mounted();
  native.report.mockRejectedValueOnce(new Error("owned failure"));
  await act(async () => prepare(7));
  expect(native.ack).toHaveBeenCalledWith({ lease: 42, round: 7, safe: false, capture: empty });
  expect(box).toBeEnabled();
  await act(async () => prepare(8));
  expect(native.ack).toHaveBeenLastCalledWith({ lease: 42, round: 8, safe: true, capture: empty });
  expect(box).toBeDisabled();
  act(() => cancel(7));
  expect(box).toBeDisabled();
  act(() => cancel(8));
  expect(box).toBeEnabled();
});

test("cancelling during the final report leaves late replies unable to ACK or unlock a retry", async () => {
  const box = await mounted();
  let resume!: (accepted: boolean) => void;
  native.report.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resume = resolve;
      }),
  );
  act(() => prepare(7));
  expect(box).toBeDisabled();
  act(() => cancel(7));
  expect(box).toBeEnabled();
  fireEvent.change(box, { target: { value: "new draft" } });
  await act(async () => prepare(8));
  await act(async () => resume(true));
  expect(box).toBeDisabled();
  expect(native.ack.mock.calls).toEqual([
    [
      {
        lease: 42,
        round: 8,
        safe: true,
        capture: { lease: 42, revision: 1, hasDraft: true },
      },
    ],
  ]);
});

test("IME composition and in-flight save both reject preparation without touching the input", async () => {
  const wire = new NotesWire();
  let complete!: (value: unknown) => void;
  wire.handlers["notes.append"] = () =>
    new Promise((resolve) => {
      complete = resolve;
    });
  const box = await mounted(wire);
  fireEvent.compositionStart(box);
  fireEvent.change(box, { target: { value: "한" } });
  await act(async () => prepare(7));
  expect(native.ack).toHaveBeenLastCalledWith(expect.objectContaining({ round: 7, safe: false }));
  expect(box).toBeEnabled();
  expect(box).toHaveValue("한");
  fireEvent.compositionEnd(box);
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect(wire.requests("notes.append")).toHaveLength(1));
  await act(async () => prepare(8));
  expect(native.ack).toHaveBeenLastCalledWith(expect.objectContaining({ round: 8, safe: false }));
  expect(box).toHaveValue("한");
  await act(async () => complete({ path: "inbox.md", rev: {} }));
  expect(box).toHaveValue("");
  await act(async () => prepare(9));
  expect(native.ack).toHaveBeenLastCalledWith({ lease: 42, round: 9, safe: true, capture: { ...empty, revision: 2 } });
});

test("DOM input ahead of its change event is retained and cannot be acknowledged as clean", async () => {
  const box = await mounted();
  box.value = "late edit";
  await act(async () => prepare(7));
  expect(native.ack).toHaveBeenLastCalledWith({
    lease: 42,
    round: 7,
    safe: false,
    capture: { ...empty, revision: 1, hasDraft: true },
  });
  expect(box).toBeEnabled();
  expect(sessionStorage.getItem(DRAFT_KEY)).toBe("late edit");
});

test("other WebViews do not claim a capture lease", async () => {
  native.label = "main";
  render(<NativeCaptureSession>{null}</NativeCaptureSession>);
  await act(async () => {});
  expect(events.size).toBe(0);
  expect(native.invoke).not.toHaveBeenCalled();
});

test("a superseded registration renews its lease without dropping a draft or duplicating listeners", async () => {
  vi.useFakeTimers();
  native.ready.mockResolvedValueOnce(42).mockResolvedValueOnce(43);
  native.report.mockResolvedValueOnce(false);
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    session.getState().change("typed while connecting");
    await vi.advanceTimersByTimeAsync(1000);
    expect(native.report.mock.calls).toEqual([
      [{ lease: 42, revision: 1, hasDraft: true }],
      [{ lease: 43, revision: 1, hasDraft: true }],
    ]);
    expect(native.listen).toHaveBeenCalledTimes(2);
    expect(session.getState().text).toBe("typed while connecting");
  } finally {
    stop();
  }
});

test("a failed read is unknown until the actual stored draft can be checked", async () => {
  vi.useFakeTimers();
  sessionStorage.setItem(DRAFT_KEY, "restored fixture");
  const failed = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("storage offline");
  });
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    await vi.advanceTimersByTimeAsync(0);
    expect(native.report).not.toHaveBeenCalled();
    failed.mockRestore();
    await vi.advanceTimersByTimeAsync(1000);
    expect(native.report.mock.calls).toEqual([[{ ...empty, hasDraft: true }]]);
    expect(session.getState().text).toBe("restored fixture");
  } finally {
    stop();
  }
});

test("a lost ACK reply stays frozen until native rejects the round, and a late prepare cannot freeze it again", async () => {
  vi.useFakeTimers();
  native.ack.mockRejectedValueOnce(new Error("owned failure"));
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    await vi.advanceTimersByTimeAsync(0);
    prepare(7);
    await vi.advanceTimersByTimeAsync(0);
    expect(session.getState().frozen).toBe(7);
    await vi.advanceTimersByTimeAsync(1000);
    expect(native.ack).toHaveBeenLastCalledWith(expect.objectContaining({ round: 7, safe: false }));
    expect(session.getState().frozen).toBeNull();
    cancel(8);
    prepare(8);
    expect(session.getState().frozen).toBeNull();
  } finally {
    stop();
  }
});

test("an unexpected edit after freeze revokes approval even if its draft report fails", async () => {
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    await waitFor(() => expect(native.report).toHaveBeenCalledTimes(1));
    await act(async () => prepare(7));
    expect(session.getState().frozen).toBe(7);
    native.report.mockRejectedValueOnce(new Error("owned failure"));
    await act(async () => {
      session.getState().change("late edit");
    });
    expect(native.ack).toHaveBeenLastCalledWith({
      lease: 42,
      round: 7,
      safe: false,
      capture: { lease: 42, revision: 1, hasDraft: true },
    });
    expect(session.getState().text).toBe("late edit");
    expect(session.getState().frozen).toBeNull();
  } finally {
    stop();
  }
});

test("an unanswered listener or registration does not strand the renderer or install a stale lease", async () => {
  vi.useFakeTimers();
  const unlisten = vi.fn();
  let deliver!: (off: typeof unlisten) => void;
  let register!: (lease: number) => void;
  native.listen.mockImplementationOnce(
    () =>
      new Promise((done) => {
        deliver = done;
      }),
  );
  native.ready.mockImplementationOnce(
    () =>
      new Promise((done) => {
        register = done;
      }),
  );
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    session.getState().change("retained");
    await vi.advanceTimersByTimeAsync(12_000);
    expect(native.report.mock.calls).toEqual([[{ lease: 42, revision: 1, hasDraft: true }]]);
    deliver(unlisten);
    register(41);
    await vi.advanceTimersByTimeAsync(1000);
    expect(unlisten).toHaveBeenCalledOnce();
    expect(native.invoke).toHaveBeenCalledWith("quit_window_not_ready", { lease: 41 });
    expect(native.report).toHaveBeenCalledTimes(1);
    prepare(50);
    await vi.advanceTimersByTimeAsync(0);
    expect(native.ack).toHaveBeenLastCalledWith(expect.objectContaining({ lease: 42, safe: true }));
  } finally {
    stop();
  }
});

test("an unanswered idle report retries and a late negative response cannot replace the current registration", async () => {
  vi.useFakeTimers();
  let finish!: (sent: boolean) => void;
  native.report.mockImplementationOnce(
    () =>
      new Promise((done) => {
        finish = done;
      }),
  );
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    await vi.advanceTimersByTimeAsync(6000);
    expect(native.report.mock.calls).toEqual([[empty], [empty]]);
    finish(false);
    await vi.advanceTimersByTimeAsync(1000);
    expect(native.ready).toHaveBeenCalledTimes(1);
    expect(native.report).toHaveBeenCalledTimes(2);
  } finally {
    stop();
  }
});

test("an unanswered final report refuses a round and ignores the late positive report", async () => {
  vi.useFakeTimers();
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    await vi.advanceTimersByTimeAsync(0);
    let finish!: (sent: boolean) => void;
    native.report.mockImplementationOnce(
      () =>
        new Promise((done) => {
          finish = done;
        }),
    );
    prepare(7);
    await vi.advanceTimersByTimeAsync(5000);
    expect(native.ack.mock.calls).toEqual([[{ round: 7, lease: 42, capture: empty, safe: false }]]);
    expect(session.getState().frozen).toBeNull();
    finish(true);
    await vi.advanceTimersByTimeAsync(1000);
    expect(native.ack).toHaveBeenCalledTimes(1);
  } finally {
    stop();
  }
});

test("an unanswered ACK keeps input frozen until native refuses, including after the late positive reply", async () => {
  vi.useFakeTimers();
  let positive!: (accepted: boolean) => void;
  let negative!: (accepted: boolean) => void;
  native.ack
    .mockImplementationOnce(
      () =>
        new Promise((done) => {
          positive = done;
        }),
    )
    .mockImplementationOnce(
      () =>
        new Promise((done) => {
          negative = done;
        }),
    );
  const session = createCaptureSession();
  const stop = guardCapture(session);
  try {
    await vi.advanceTimersByTimeAsync(0);
    prepare(7);
    await vi.advanceTimersByTimeAsync(6000);
    expect(native.ack.mock.calls).toEqual([
      [{ round: 7, lease: 42, capture: empty, safe: true }],
      [{ round: 7, lease: 42, capture: empty, safe: false }],
    ]);
    positive(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(session.getState().frozen).toBe(7);
    negative(false);
    await vi.advanceTimersByTimeAsync(31_000);
    expect(session.getState().frozen).toBeNull();
    expect(native.ack).toHaveBeenCalledTimes(2);
  } finally {
    stop();
  }
});
