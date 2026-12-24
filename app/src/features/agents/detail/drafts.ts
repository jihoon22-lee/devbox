import { create } from "zustand";
import { persist } from "zustand/middleware";
import { safeStorage, stringMap } from "./storage";
export const useDrafts = create<{
  text: Record<string, string>;
  revisions: Record<string, number>;
  set: (id: string, text: string) => void;
  append: (id: string, text: string) => void;
  /** `append`, unless the draft already holds `text`: asking again adds no second copy. */
  appendOnce: (id: string, text: string) => void;
}>()(
  persist(
    (set, get) => ({
      text: {},
      revisions: {},
      set: (id, text) =>
        set({
          text: { ...get().text, [id]: text },
          revisions: { ...get().revisions, [id]: (get().revisions[id] ?? 0) + 1 },
        }),
      append: (id, text) => {
        const previous = get().text[id] ?? "";
        get().set(id, `${previous}${previous && !previous.endsWith("\n") ? "\n" : ""}${text}`);
      },
      appendOnce: (id, text) => {
        if (!(get().text[id] ?? "").includes(text)) get().append(id, text);
      },
    }),
    {
      name: "devbox.agentDrafts",
      storage: safeStorage,
      partialize: (state) => ({ text: state.text }),
      merge: (saved, current) => ({ ...current, text: stringMap((saved as { text?: unknown } | null)?.text) }),
    },
  ),
);

/**
 * Instructions and failure logs on their way, by task or run. Outside the screen that sent them: a look at
 * another tab must not offer the same text again.
 */
export const useSending = create<{ keys: Record<string, boolean> }>(() => ({ keys: {} }));
export const markSending = (key: string, on: boolean) =>
  useSending.setState(({ keys }) => ({ keys: { ...keys, [key]: on } }));
