/** What the one tools pane shows. Memory only: an address or a button says it anew. */
import { create } from "zustand";
import { findPane, type Layout } from "../../workbench/layout";
import { openTarget, type Show } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import type { ToolsSearch } from "./search";

interface ToolsView {
  view: Omit<ToolsSearch, "path">;
  /** A request file an address named. The pane opens it once and takes it away. */
  path?: { root?: string; path: string; tried?: number };
  show(search: ToolsSearch): void;
  /** Asked for while the pane opened behind: taken when the user goes there. */
  waiting?: ToolsSearch;
  later(search: ToolsSearch): void;
}

export const useToolsView = create<ToolsView>((set) => ({
  view: {},
  show({ path, ...view }) {
    set({ view, path: path ? { root: view.root, path } : undefined, waiting: undefined });
  },
  later(waiting) {
    set({ waiting });
  },
}));

const inFront = (layout: Layout) => {
  const at = findPane(layout, "page:tools");
  return !!at && at.tab.id === layout.active && at.tab.focused === "page:tools";
};

/**
 * For the drawn pane: it takes what a behind address asked for now, when it was hidden until here, or
 * else when the user moves into it.
 */
export function takeWaiting(): () => void {
  const take = () => {
    const { waiting, show } = useToolsView.getState();
    if (waiting) show(waiting);
  };
  take();
  return useWorkbench.subscribe((now, before) => {
    if (now.layout !== before.layout && inFront(now.layout) && !inFront(before.layout)) take();
  });
}

/** Chooses the view and opens `page:tools`. `false` over the tab limit and outside the main window. */
export function openTools(search: ToolsSearch, options?: { show?: Show }): boolean {
  if (!openTarget({ kind: "page", name: "tools" }, options)) return false;
  useToolsView.getState().show(search);
  return true;
}
