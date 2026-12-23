import { create } from "zustand";
import { openTarget } from "../../workbench/open";
import type { ObservationView } from "./ObservationNavigation";

/** The view of the system pane: kept while its tab is hidden, not saved. */
export const useSystemView = create<{ view: ObservationView; set(view: ObservationView): void }>((set) => ({
  view: "ports",
  set: (view) => set({ view }),
}));

export function openSystem(view?: ObservationView): void {
  if (view) useSystemView.getState().set(view);
  openTarget({ kind: "page", name: "system" });
}
