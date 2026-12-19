import { afterEach, expect, test, vi } from "vitest";
import { captureKey, saveCaptureDraft, submitCapture } from "./capture";

const native = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  native.invoke.mockReset();
  sessionStorage.clear();
});

test("IME composition and Shift+Enter do not submit; Esc keeps the draft", () => {
  expect(captureKey({ key: "Enter", shiftKey: false, isComposing: true, keyCode: 13 })).toBe("none");
  expect(captureKey({ key: "Enter", shiftKey: false, isComposing: false, keyCode: 229 })).toBe("none");
  expect(captureKey({ key: "Enter", shiftKey: true, isComposing: false, keyCode: 13 })).toBe("none");
  expect(captureKey({ key: "Escape", shiftKey: false, isComposing: false, keyCode: 27 })).toBe("hide");
});

test("Enter sends one inbox capture and hides only after success", async () => {
  let finish!: () => void;
  const append = vi.fn(
    () =>
      new Promise<void>((r) => {
        finish = r;
      }),
  );
  const hide = vi.fn(async () => {});
  const saved: string[] = [];
  const pending = submitCapture("owned draft", append, hide, (text) => saved.push(text));
  expect(append).toHaveBeenCalledWith({ target: "inbox", format: "capture", text: "owned draft" });
  expect(hide).not.toHaveBeenCalled();
  finish();
  await pending;
  expect(append).toHaveBeenCalledTimes(1);
  expect(saved).toEqual([""]);
  expect(hide).toHaveBeenCalledTimes(1);
});

test("failed append preserves draft and never hides the window", async () => {
  const hide = vi.fn();
  const clear = vi.fn();
  await expect(
    submitCapture(
      "keep",
      async () => {
        throw Error("failed");
      },
      hide,
      clear,
    ),
  ).rejects.toThrow("failed");
  expect(hide).not.toHaveBeenCalled();
  expect(clear).not.toHaveBeenCalled();
});

test("outside the desktop app the draft stays in the session and nothing is reported", () => {
  expect(saveCaptureDraft("browser draft")).toBe(true);
  expect(sessionStorage.getItem("devbox.capture.draft")).toBe("browser draft");
  expect(native.invoke).not.toHaveBeenCalled();
});

test("a later edit prevents a completed save from clearing or hiding it", async () => {
  const hide = vi.fn();
  const clear = vi.fn();
  await submitCapture(
    "old draft",
    async () => {},
    hide,
    clear,
    () => false,
  );
  expect(clear).not.toHaveBeenCalled();
  expect(hide).not.toHaveBeenCalled();
});
