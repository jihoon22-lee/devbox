import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect } from "react";

/** Updates the native Tauri popout window title (no-op on the main window or browser mode). */
export function usePopoutTitle(title: string | undefined, enabled = true) {
  useEffect(() => {
    if (!enabled || !("__TAURI_INTERNALS__" in window)) return;
    const clean = title?.trim();
    if (!clean) return;
    try {
      if (!getCurrentWindow().label.startsWith("popout-")) return;
    } catch {
      return;
    }
    void invoke("popout_set_title", { title: clean }).catch(() => {});
  }, [title, enabled]);
}
