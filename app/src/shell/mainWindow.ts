import { getCurrentWindow } from "@tauri-apps/api/window";

/** The same window test as the shell's `ownsAttention`: popouts leave app-wide actions to the main window. */
export function mainWindow(): boolean {
  if ("__TAURI_INTERNALS__" in window) return getCurrentWindow().label === "main";
  return !window.name.startsWith("popout-") && !window.location.pathname.startsWith("/popout/");
}
