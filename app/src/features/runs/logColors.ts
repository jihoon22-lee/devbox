import { create } from "zustand";

const key = "devbox.logColors";

function storedColors() {
  try {
    return localStorage.getItem(key) !== "off";
  } catch {
    return true;
  }
}

export const useLogColors = create<{ enabled: boolean; toggle: () => void }>((set, get) => ({
  enabled: storedColors(),
  toggle: () => {
    const enabled = !get().enabled;
    set({ enabled });
    try {
      localStorage.setItem(key, enabled ? "on" : "off");
    } catch {
      // The preference still applies to every log view in this window.
    }
  },
}));
