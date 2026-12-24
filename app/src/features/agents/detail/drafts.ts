import { create } from "zustand";
import { persist } from "zustand/middleware";
import { safeStorage, stringMap } from "./storage";

/**
 * `draft` with `text` at its end, a blank line between. Unlike `appendOnce` only an end that is
 * `text` counts as already there: a short instruction is often part of a longer draft.
 */
export function appendLast(draft: string, text: string): string {
  if (draft.endsWith(text)) return draft;
  const before = draft.replace(/\n+$/, "");
  return before ? `${before}\n\n${text}` : text;
}

const NAME = "devbox.agentDrafts";
/** The drafts this window is composing (Korean input) right now. */
export const composingDrafts = new Set<string>();
/** While another window's drafts are taken over: they are stored already. */
let following = false;
// `safeStorage` always exists: its getter does not throw.
const kept = safeStorage!;
const storage: typeof kept = {
  ...kept,
  setItem: (name, value) => (following ? undefined : kept.setItem(name, value)),
};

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
      name: NAME,
      storage,
      partialize: (state) => ({ text: state.text }),
      merge: (saved, current) => ({ ...current, text: stringMap((saved as { text?: unknown } | null)?.text) }),
    },
  ),
);

function storedDrafts(raw: string | null) {
  try {
    return stringMap((JSON.parse(raw ?? "{}") as { state?: { text?: unknown } } | null)?.state?.text);
  } catch {
    return {};
  }
}

// Every window shows the same drafts, so that a text sent in one is not sent again from another. A box
// takes over a change only while it holds what was stored before: what was written here wins.
window.addEventListener("storage", (event) => {
  if (event.key !== NAME) return;
  const before = storedDrafts(event.oldValue);
  const after = storedDrafts(event.newValue);
  const { text, revisions } = useDrafts.getState();
  const next = { text: { ...text }, revisions: { ...revisions } };
  let changed = false;
  for (const id of new Set([...Object.keys(before), ...Object.keys(after)])) {
    const value = after[id] ?? "";
    const held = text[id] ?? "";
    if (held === value || held !== (before[id] ?? "") || composingDrafts.has(id)) continue;
    next.text[id] = value;
    next.revisions[id] = (revisions[id] ?? 0) + 1;
    changed = true;
  }
  if (!changed) return;
  following = true;
  try {
    useDrafts.setState(next);
  } finally {
    following = false;
  }
});

/**
 * Instructions and failure logs on their way, by task or run. Outside the screen that sent them: a look at
 * another tab must not offer the same text again.
 */
export const useSending = create<{ keys: Record<string, boolean> }>(() => ({ keys: {} }));
export const markSending = (key: string, on: boolean) =>
  useSending.setState(({ keys }) => ({ keys: { ...keys, [key]: on } }));
