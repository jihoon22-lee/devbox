import type { McpEvent, McpInput, McpViewEvent, McpViewInput } from "../../../../../rpc/gen/rpc";
import { mainWindow } from "../../../../../shell/mainWindow";

export function supportsViews() {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window && mainWindow();
}
type Listener = (closed?: string) => void;
interface Active {
  action: McpViewInput;
  settled?: () => void;
  resolve: (event: McpViewEvent) => void;
  reject: (reason: string) => void;
}
export interface ViewSession {
  ask(action: McpViewInput, signal?: AbortSignal, settled?: () => void): Promise<McpViewEvent>;
  listen(listener: Listener): () => void;
}

export class ViewLink implements ViewSession {
  private active = new Map<string, Active>();
  private listeners = new Set<Listener>();
  private late = new Set<string>();
  private ended = false;
  constructor(
    private next: () => string,
    private send: (input: McpInput) => void,
  ) {}
  listen(listener: Listener) {
    if (this.ended) {
      listener();
      return () => {};
    }
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
  end() {
    if (this.ended) return;
    this.ended = true;
    for (const { reject } of this.active.values()) reject("view_session");
    this.late.clear();
    for (const notify of this.listeners) notify();
    this.listeners.clear();
  }
  consume(event: McpEvent) {
    if (event.type === "failed" || event.type === "closed") {
      this.end();
      return false;
    }
    if (event.type !== "view" && event.type !== "error" && event.type !== "cancelled" && event.type !== "result")
      return false;
    const pending = this.active.get(event.id);
    if (event.type === "view" && event.event.type === "closed" && !event.id) {
      for (const notify of this.listeners) notify(event.event.view);
      return true;
    }
    if (!pending) {
      if (this.late.delete(event.id) && event.type === "view" && event.event.type === "opened")
        void this.ask({ type: "close", view: event.event.view }).catch(() => {});
      return event.type === "view";
    }
    // A catalog change may synchronously close the window in this same batch,
    // before the rejected promise runs. Record a proven outcome first.
    if (
      pending.action.type === "approve" &&
      ((event.type === "error" && event.code === -32602) ||
        (event.type === "view" && event.event.type === "result" && event.event.view === pending.action.view))
    ) {
      pending.settled?.();
    }
    if (event.type === "view") {
      if (pending.action.type !== "open" && event.event.view !== pending.action.view) pending.reject("view_stale");
      else pending.resolve(event.event);
    } else if (event.type === "error" && event.code === -32001) {
      // Message text alone cannot be proof that a call was refused before dispatch.
      pending.reject("view_remote");
    } else
      pending.reject(
        event.type === "error" ? event.message : event.type === "cancelled" ? "cancelled" : "view_protocol",
      );
    return true;
  }
  ask(action: McpViewInput, signal?: AbortSignal, settled?: () => void): Promise<McpViewEvent> {
    if (this.ended) return Promise.reject(new Error("view_session"));
    if (signal?.aborted) return Promise.reject(new Error("cancelled"));
    if (this.active.size >= 8) return Promise.reject(new Error("view_busy"));
    const id = this.next();
    return new Promise<McpViewEvent>((resolve, reject) => {
      const finish = () => {
        this.active.delete(id);
        clearTimeout(timer);
        signal?.removeEventListener("abort", abort);
      };
      const abort = () => {
        finish();
        reject(new Error("cancelled"));
        if (this.ended) return;
        if (action.type === "open" && this.late.size < 32) this.late.add(id);
        try {
          this.send({ type: "cancel", id });
        } catch {
          this.end();
        }
      };
      const timer = setTimeout(abort, action.type === "close" ? 2000 : 65000);
      signal?.addEventListener("abort", abort, { once: true });
      this.active.set(id, {
        action,
        settled,
        resolve: (event) => {
          finish();
          resolve(event);
        },
        reject: (reason) => {
          finish();
          reject(new Error(reason));
        },
      });
      try {
        this.send({ type: "view", id, action });
      } catch (e) {
        if (e instanceof Error && e.message === "view_busy") this.active.get(id)?.reject("view_busy");
        else this.end();
      }
    });
  }
}
