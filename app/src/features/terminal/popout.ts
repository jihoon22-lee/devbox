import { invoke } from "@tauri-apps/api/core";

export type PopoutKind = "terminal" | "agent" | "agents-grid" | "note" | "code" | "capture";
/** Browser creation already starts a fresh document. Native creation returns only the verified label. */
export type NoteDestination = { label: string; browser?: Window };
const pending = new Map<string, Promise<void | NoteDestination>>();
const browserWindows = new Map<string, Window>();
function toHex(bytes: Uint8Array) {
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}
// Hex-encode UTF-8 rather than replacing punctuation, which would collide for IDs.
export function popoutLabel(kind: PopoutKind, id?: string) {
  const encoded = id === undefined ? "main" : toHex(new TextEncoder().encode(id));
  return `popout-${kind}-${encoded}`;
}
// Matches `app/src-tauri/src/core/popout.rs` (`Kind::target`): IDs longer than 32 UTF-8 bytes
// are SHA-256 hashed (`h-<64 hex>`) so Tauri/Win32 window labels stay bounded.
export async function nativePopoutLabel(kind: PopoutKind, id?: string): Promise<string> {
  if (id === undefined) return `popout-${kind}-main`;
  const bytes = new TextEncoder().encode(id);
  if (bytes.length <= 32) return `popout-${kind}-${toHex(bytes)}`;
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return `popout-${kind}-h-${toHex(new Uint8Array(digest))}`;
}
export function openPopout(kind: PopoutKind, id?: string): Promise<void | NoteDestination> {
  const label = popoutLabel(kind, id);
  const existing = pending.get(label);
  if (existing) return existing;
  const query = new URLSearchParams(location.search);
  const search = new URLSearchParams();
  const gateway = query.get("gateway");
  if (gateway) search.set("gateway", gateway);
  if (query.get("renderer") === "dom") search.set("renderer", "dom");
  const path = `/popout/${kind}${id === undefined ? "" : `/${encodeURIComponent(id)}`}${search.size ? `?${search}` : ""}`;
  const operation = (async () => {
    if (!("__TAURI_INTERNALS__" in window)) {
      const previous = browserWindows.get(label);
      const popup = previous && !previous.closed ? previous : window.open(path, label, "width=1000,height=700");
      if (!popup) throw new Error("Popout blocked");
      browserWindows.set(label, popup);
      popup.focus();
      if (kind === "note" && popup === previous) return { label, browser: popup };
      return;
    }
    try {
      const expected = await nativePopoutLabel(kind, id);
      const created = await invoke<unknown>("popout_create", { kind, id: id ?? null });
      if (created !== expected) throw new Error("Unexpected popout identity");
      if (kind === "note") return { label: expected };
    } catch {
      throw new Error("새 창을 열지 못했습니다. 앱 상태를 확인하고 다시 시도하세요.");
    }
  })();
  pending.set(label, operation);
  void operation
    .finally(() => {
      if (pending.get(label) === operation) pending.delete(label);
    })
    .catch(() => {});
  return operation;
}
