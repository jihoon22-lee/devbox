import { getCurrentWindow } from "@tauri-apps/api/window";
import { type GateListener, watchGate } from "./shell/watchGate";

// Also loaded directly by index.html. ES modules evaluate once for the same URL.
export const startup = "__TAURI_INTERNALS__" in window && getCurrentWindow().label === "main" ? startMain() : undefined;
export type MainStartup = ReturnType<typeof startMain>;

function startMain() {
  let latest: Parameters<GateListener>[0] | undefined;
  let listener: GateListener | undefined;
  let closed = false;
  const stop = watchGate((value) => {
    latest = value;
    listener?.(value);
  });
  const dispose = () => {
    if (closed) return;
    closed = true;
    listener = undefined;
    latest = undefined;
    window.removeEventListener("pagehide", dispose);
    stop();
  };
  window.addEventListener("pagehide", dispose, { once: true });
  return (receive: GateListener) => {
    if (closed || listener) return;
    window.removeEventListener("pagehide", dispose);
    listener = receive;
    if (latest !== undefined) receive(latest);
    return () => {
      if (listener !== receive) return;
      listener = undefined;
      // StrictMode immediately reattaches the gate during the same task.
      queueMicrotask(() => {
        if (!listener) dispose();
      });
    };
  };
}
