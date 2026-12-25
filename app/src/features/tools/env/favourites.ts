import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";

const storage = createJSONStorage<{ ids: string[] }>(() => ({
  getItem: (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  },
  setItem: (key, value) => {
    try {
      localStorage.setItem(key, value);
    } catch {
      /* Favourites still work in memory. */
    }
  },
  removeItem: (key) => {
    try {
      localStorage.removeItem(key);
    } catch {
      /* Storage may be blocked. */
    }
  },
}));

/** Tools kept at the top of the environment check, in the order they were added; each PC its own. */
export const useFavouriteTools = create<{ ids: string[]; toggle(id: string): void }>()(
  persist(
    (set) => ({
      ids: [],
      toggle: (id) =>
        set(({ ids }) => ({ ids: ids.includes(id) ? ids.filter((other) => other !== id) : [...ids, id] })),
    }),
    {
      name: "devbox.toolFavourites",
      storage,
      partialize: ({ ids }) => ({ ids }),
      merge: (saved, current) => {
        const ids = (saved as { ids?: unknown } | undefined)?.ids;
        return { ...current, ids: Array.isArray(ids) ? ids.filter((id) => typeof id === "string") : [] };
      },
    },
  ),
);
