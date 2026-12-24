import { create } from "zustand";

/** The rename whose result the notes list shows, until it is dismissed. */
export const useRenameReport = create<{ opId?: string; show(opId: string): void; dismiss(): void }>((set) => ({
  opId: undefined,
  show: (opId) => set({ opId }),
  dismiss: () => set({ opId: undefined }),
}));
