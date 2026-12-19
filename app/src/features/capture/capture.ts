import { invoke } from "@tauri-apps/api/core";
import type { AppendNote } from "../../rpc/gen/rpc";

export const DRAFT_KEY = "devbox.capture.draft";
export type CaptureDraft = { lease: number; revision: number; hasDraft: boolean };

/** Leave time for a negative ACK before native's 30 s deadline. A late registration
 * still owns a listener or lease, so release it without consuming its stale result. */
export function captureReply<T>(request: Promise<T>, releaseLate?: (value: T) => void): Promise<T | undefined> {
  return new Promise((resolve) => {
    let expired = false;
    const timer = setTimeout(() => {
      expired = true;
      resolve(undefined);
    }, 5000);
    void request.then(
      (value) => {
        clearTimeout(timer);
        if (expired) releaseLate?.(value);
        else resolve(value);
      },
      () => {
        clearTimeout(timer);
        resolve(undefined);
      },
    );
  });
}
export function captureKey(event: {
  key: string;
  shiftKey: boolean;
  isComposing: boolean;
  keyCode: number;
}): "none" | "submit" | "hide" {
  if (event.isComposing || event.keyCode === 229) return "none";
  if (event.key === "Escape") return "hide";
  return event.key === "Enter" && !event.shiftKey ? "submit" : "none";
}
export function readCaptureDraft(): string | null {
  try {
    return sessionStorage.getItem(DRAFT_KEY) ?? "";
  } catch {
    return null;
  }
}
/** Only this window knows the text. Every edit has a distinct revision, including replacements. */
export function reportCaptureDraft({ lease, revision, hasDraft }: CaptureDraft): Promise<boolean | undefined> {
  return captureReply(invoke<boolean>("capture_draft", { lease, revision, hasDraft }));
}
export function saveCaptureDraft(text: string): boolean {
  try {
    if (text) sessionStorage.setItem(DRAFT_KEY, text);
    else sessionStorage.removeItem(DRAFT_KEY);
    return true;
  } catch {
    return false;
  }
}
export async function hideCapture() {
  if ("__TAURI_INTERNALS__" in window) await invoke("capture_hide");
  else window.close();
}
export async function submitCapture(
  text: string,
  append: (params: AppendNote) => Promise<unknown>,
  hide: () => Promise<void>,
  clear: (text: string) => void,
  current = () => true,
) {
  if (!text.trim()) return;
  await append({ target: "inbox", text, format: "capture" });
  if (!current()) return;
  clear("");
  await hide();
}
