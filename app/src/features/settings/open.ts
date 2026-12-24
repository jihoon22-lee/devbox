import { create } from "zustand";
export const SETTINGS_TABS = [
  "general",
  "notes",
  "activity",
  "agents",
  "secrets",
  "shortcuts",
  "diagnostics",
  "performance",
  "about",
] as const;
export type SettingsTab = (typeof SETTINGS_TABS)[number];
export const useSettingsUi = create<{ tab: SettingsTab; setTab(tab: SettingsTab): void }>((set) => ({
  tab: "general",
  setTab: (tab) => set({ tab }),
}));
let navigate: (() => void) | undefined;
export function registerSettingsNavigation(callback: () => void) {
  navigate = callback;
  return () => {
    if (navigate === callback) navigate = undefined;
  };
}
/** Without a tab the one seen last. */
export function openSettings(tab?: SettingsTab) {
  if (tab) useSettingsUi.getState().setTab(tab);
  navigate?.();
}
