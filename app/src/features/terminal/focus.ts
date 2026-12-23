import { create } from "zustand";
export const useTerminalFocus = create<{
  byProject: Record<string, string>;
  bells: Record<string, boolean>;
  focus: (project: string, id: string) => void;
  ring: (id: string) => void;
}>((set) => ({
  byProject: {},
  bells: {},
  focus: (project, id) =>
    set((state) => ({ byProject: { ...state.byProject, [project]: id }, bells: { ...state.bells, [id]: false } })),
  ring: (id) => set((state) => ({ bells: { ...state.bells, [id]: true } })),
}));
