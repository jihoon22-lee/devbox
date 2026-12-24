import { create } from "zustand";

/** The shells whose bell rang while the user was elsewhere. */
export const useBells = create<{ bells: Record<string, true>; ring(id: string): void; clear(id: string): void }>(
  (set) => ({
    bells: {},
    ring: (id) => set((state) => (state.bells[id] ? state : { bells: { ...state.bells, [id]: true } })),
    clear: (id) =>
      set((state) => {
        if (!state.bells[id]) return state;
        const { [id]: _, ...bells } = state.bells;
        return { bells };
      }),
  }),
);
