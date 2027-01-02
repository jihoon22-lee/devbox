import { Channel, invoke } from "@tauri-apps/api/core";
import { useToasts } from "../../../../../ui/Toast";
import { supportsViews } from "./link";

export type NativeEvent = { type: "message"; json: string } | { type: "failed" } | { type: "closed" };
type Notification =
  | { type: "message"; sequence: number; json: string }
  | { type: "failed" }
  | { type: "closed" }
  | { type: "cleanup"; stopped: boolean; removed: boolean };
export type WindowAction =
  | { type: "send"; json: string }
  | { type: "resize"; width: number; height: number }
  | { type: "visible"; show: boolean }
  | { type: "close" };
export interface ViewWindow {
  open(receive: (event: NativeEvent) => void): Promise<void>;
  action(action: WindowAction): Promise<void>;
}

/** This channel belongs to one randomly keyed native window. Never pass a
 * script, target URL, caller name, or Tauri command received from a view. */
export function nativeWindow(): ViewWindow {
  const key = crypto.randomUUID();
  let pending: Promise<void> | undefined;
  let closing = false;
  let failed = false;
  let current = 0;
  let sending = false;
  return {
    async open(receive) {
      if (!supportsViews() || closing || pending) throw new Error("view_unavailable");
      function fail() {
        if (closing || failed) return;
        failed = true;
        receive({ type: "failed" });
      }
      // Do not let the renderer's ability to consume messages be inferred
      // from the native bridge queuing a message. Coalesce a burst into one ACK.
      async function drain() {
        if (sending) return;
        sending = true;
        try {
          await pending;
          while (!closing && !failed) {
            const sequence = current;
            await invoke("mcp_window_action", { key, action: { type: "ack", sequence } });
            if (sequence === current) break;
          }
        } catch {
          fail();
        } finally {
          sending = false;
        }
      }
      const sink = new Channel<Notification>((event) => {
        if (event.type === "cleanup") {
          if (!event.stopped || !event.removed) {
            useToasts.getState().push({
              tone: "warn",
              title: "MCP 앱 임시 폴더 정리 확인 필요",
              body: event.stopped
                ? "Windows가 임시 폴더를 아직 사용 중이거나 소유권을 확인할 수 없습니다."
                : "격리 브라우저 종료를 확인하지 못했습니다.",
            });
          }
          return;
        }
        if (closing || failed) return;
        if (event.type === "message") {
          if (event.sequence !== current + 1) {
            fail();
            return;
          }
          current = event.sequence;
          receive({ type: "message", json: event.json });
          void drain();
        } else receive(event);
      });
      pending = invoke<void>("mcp_window_open", { key, sink });
      return pending;
    },
    async action(action) {
      if (closing) return;
      if (action.type === "close") {
        closing = true;
        if (!pending) return;
      }
      if (!pending) throw new Error("view_session");
      await pending;
      if (!closing || action.type === "close") await invoke<void>("mcp_window_action", { key, action });
    },
  };
}
