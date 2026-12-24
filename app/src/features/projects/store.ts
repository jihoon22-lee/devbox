import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { mainWindow } from "../../shell/mainWindow";

/** What the lists show: everything, only work linked to no project, or one project. */
export type Scope = { kind: "all" } | { kind: "unlinked" } | { kind: "project"; id: string };
export const scopeOf = (state: { id?: string; unlinked: boolean }): Scope => {
  if (state.id) return { kind: "project", id: state.id };
  return state.unlinked ? { kind: "unlinked" } : { kind: "all" };
};
interface CurrentProject {
  id?: string;
  unlinked: boolean;
  /** An ID chooses that project; `undefined` chooses everything. */
  set(id: string | undefined): void;
  showUnlinked(): void;
}
const storage = createJSONStorage<{ id?: string; unlinked?: boolean }>(() => ({
  getItem: (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  },
  setItem: (key, value) => {
    // A popout changes only its own scope: the saved one is what the main window starts with.
    if (!mainWindow()) return;
    try {
      localStorage.setItem(key, value);
    } catch {
      /* Selection still works in memory. */
    }
  },
  removeItem: (key) => {
    if (!mainWindow()) return;
    try {
      localStorage.removeItem(key);
    } catch {
      /* Storage may be blocked. */
    }
  },
}));
export function createCurrentProjectStore() {
  return create<CurrentProject>()(
    persist(
      (set) => ({
        id: undefined,
        unlinked: false,
        set: (id) => set({ id, unlinked: false }),
        showUnlinked: () => set({ id: undefined, unlinked: true }),
      }),
      {
        name: "devbox.currentProject",
        storage,
        partialize: ({ id, unlinked }) => ({ id, unlinked }),
        merge: (saved, current) => {
          const value = saved && typeof saved === "object" ? (saved as { id?: unknown; unlinked?: unknown }) : {};
          const id = typeof value.id === "string" && value.id.trim() ? value.id : undefined;
          return { ...current, id, unlinked: !id && value.unlinked === true };
        },
      },
    ),
  );
}
export const useCurrentProject = createCurrentProjectStore();
