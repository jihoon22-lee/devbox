import { create } from "zustand";
import { interrupted } from "../../workbench/open";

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

/** A focus request belongs to the user's selection, not to every turn as writer. */
export function writerFocus() {
  let writer: { focus(): void } | undefined;
  let pending: (() => boolean) | undefined;
  const cancel = () => {
    document.removeEventListener("focusin", cancel, true);
    pending = undefined;
  };
  const deliver = () => {
    if (!writer || !pending) return;
    const allowed = pending();
    cancel();
    if (allowed) writer.focus();
  };
  return {
    request(mayFocus?: () => boolean) {
      const from = document.activeElement;
      pending = () => document.activeElement === from && !interrupted() && (mayFocus?.() ?? true);
      // The user can move on while fonts load or another window still has the lock.
      document.addEventListener("focusin", cancel, true);
      deliver();
    },
    open(term: { focus(): void }) {
      writer = term;
      deliver();
    },
    suspend() {
      writer = undefined;
    },
    cancel,
  };
}
