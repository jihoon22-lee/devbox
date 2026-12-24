/** What the one tools pane shows. Memory only: an address or a button says it anew. */
import { create } from "zustand";
import { openTarget, type Show } from "../../workbench/open";
import type { ToolsSearch } from "./search";

interface ToolsView {
  view: Omit<ToolsSearch, "path">;
  /** A request file an address named. The pane opens it once and takes it away. */
  path?: { root?: string; path: string };
  show(search: ToolsSearch): void;
}

export const useToolsView = create<ToolsView>((set) => ({
  view: {},
  show({ path, ...view }) {
    set({ view, path: path ? { root: view.root, path } : undefined });
  },
}));

/** Chooses the view and opens `page:tools`. `false` over the tab limit and outside the main window. */
export function openTools(search: ToolsSearch, options?: { show?: Show }): boolean {
  if (!openTarget({ kind: "page", name: "tools" }, options)) return false;
  useToolsView.getState().show(search);
  return true;
}
