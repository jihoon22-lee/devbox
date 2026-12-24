import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { askForRequest } from "../agents/chat/requested";
import { useNotifications } from "./store";

interface Attention {
  id: string;
  title: string;
  body?: string;
  visible: boolean;
  target?: RunNavigation;
}
export interface AgentNavigation {
  to: "/agents";
  search: { id: string; view: "list" };
}
export interface RunNavigation {
  to: "/runs";
  search: { projectId: string; runId?: string; task?: string };
}
export type NativeNavigation = AgentNavigation | RunNavigation;
type NavigationIntent = NativeNavigation & { sequence: number };
function mainHost() {
  return "__TAURI_INTERNALS__" in window && getCurrentWindow().label === "main";
}
function report(error: unknown) {
  console.error("네이티브 알림을 처리하지 못했습니다", error);
}
export async function nativeAttention(a: Attention) {
  if (mainHost()) await invoke("notify_attention", { a: { ...a, body: a.body ?? "" } }).catch(report);
}
export function nativeBadge(attention: number, open: number) {
  if ("__TAURI_INTERNALS__" in window) {
    if (mainHost()) void invoke("set_badge", { attention, open }).catch(report);
  } else {
    const title = attention ? `(${attention}) Devbox` : "Devbox";
    if (document.title !== title) document.title = title;
  }
}
function intent(value: unknown): value is NavigationIntent {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Partial<NavigationIntent>;
  if (!Number.isSafeInteger(candidate.sequence) || (candidate.sequence ?? 0) <= 0) return false;
  if (candidate.to === "/agents")
    return (
      candidate.search?.view === "list" &&
      typeof candidate.search.id === "string" &&
      /^[A-Za-z0-9]*$/.test(candidate.search.id)
    );
  if (candidate.to !== "/runs" || !candidate.search) return false;
  const { projectId, runId, task } = candidate.search;
  const valid = (value: unknown) => typeof value === "string" && !!value.trim();
  return (
    valid(projectId) &&
    (runId === undefined || valid(runId)) &&
    (task === undefined || valid(task)) &&
    (valid(runId) || valid(task))
  );
}
/**
 * Register before reading pending state; ack only a completed navigation while still mounted. `navigate`
 * answers `false` when the target only got a tab: its notice then stays unread.
 */
export function subscribeNativeNavigation(navigate: (target: NativeNavigation) => boolean | void | Promise<void>) {
  if (!mainHost()) return () => {};
  let cancelled = false;
  let release: (() => void) | undefined;
  let newest = 0;
  let pending = Promise.resolve();
  const receive = (value: unknown) => {
    if (cancelled || !intent(value) || value.sequence <= newest) return;
    newest = value.sequence;
    pending = pending
      .then(async () => {
        if (cancelled || value.sequence < newest) return;
        const activatedAtMs = Date.now();
        const { sequence: _sequence, ...target } = value;
        const navigated = navigate(target);
        // Before anything is drawn, and also when the task only got a tab: it is gone to once that shows.
        if (target.to === "/agents" && target.search.id) askForRequest(target.search.id);
        const shown = await navigated;
        if (!cancelled && shown !== false && target.to === "/agents" && target.search.id) {
          useNotifications.getState().markReadIfUnchanged(`agent:${target.search.id}`, activatedAtMs);
        }
        if (!cancelled) await invoke("acknowledge_navigation", { sequence: value.sequence });
      })
      .catch(report);
  };
  void listen<NavigationIntent>("devbox://navigate", (event) => receive(event.payload))
    .then(async (unlisten) => {
      if (cancelled) {
        unlisten();
        return;
      }
      release = unlisten;
      receive(await invoke<NavigationIntent | null>("pending_navigation"));
    })
    .catch(report);
  return () => {
    cancelled = true;
    release?.();
  };
}
