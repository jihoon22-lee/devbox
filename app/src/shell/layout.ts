import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { useCurrentProject } from "../features/projects/store";
import { readWorkspace, useWorkspace, watchWorkspacePreference, writeWorkspace } from "../features/projects/workspace";

interface Layout {
  listWidth: number;
  /** The user's choice, saved across restarts. */
  listCollapsed: boolean;
  /** A narrow frame hid the list. Never saved, so widening the frame shows the list again. */
  listAutoCollapsed: boolean;
  /** `showList` opened the list on a narrow frame. Never saved. */
  listShown: boolean;
  /** The saved choice `showList` set aside; it counts while `listShown`. */
  listCollapsedBefore: boolean;
  bottomOpen: boolean;
  bottomAutoCollapsed: boolean;
  /** A restored panel can attach but must never create a new shell on mount. */
  restoreBottom: boolean;
  bottomTab: string;
  bottomHeight: number;
  toggleList(): void;
  /** Opens a folded list. */
  showList(): void;
  /** Folds again the list that `showList` opened on a narrow frame. */
  settleList(): void;
  toggleBottom(): void;
  setBottomTab(tab: string): void;
  setListWidth(px: number): void;
  setBottomHeight(px: number): void;
}
export function clampSize(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}
/** Whether the list is hidden, by the user or by a narrow frame. */
export function isListCollapsed(layout: { listCollapsed: boolean; listAutoCollapsed: boolean }): boolean {
  return layout.listCollapsed || layout.listAutoCollapsed;
}
const panelState = ({
  listWidth,
  listCollapsed,
  listShown,
  listCollapsedBefore,
  bottomOpen,
  bottomAutoCollapsed,
  bottomHeight,
  bottomTab,
}: Layout) => ({
  listWidth,
  listCollapsed: listShown ? listCollapsedBefore : listCollapsed,
  bottomOpen: bottomOpen || bottomAutoCollapsed,
  bottomHeight,
  bottomTab,
});

function readPanels(value: unknown, fallback: ReturnType<typeof panelState>) {
  const panel = { ...fallback };
  if (value && typeof value === "object") {
    const v = value as Record<string, unknown>;
    if (typeof v.listWidth === "number" && Number.isFinite(v.listWidth))
      panel.listWidth = clampSize(v.listWidth, 180, 480);
    if (typeof v.bottomHeight === "number" && Number.isFinite(v.bottomHeight))
      panel.bottomHeight = clampSize(v.bottomHeight, 120, 600);
    if (typeof v.listCollapsed === "boolean") panel.listCollapsed = v.listCollapsed;
    if (typeof v.bottomOpen === "boolean") panel.bottomOpen = v.bottomOpen;
    if (v.bottomTab === "terminal" || v.bottomTab === "logs" || v.bottomTab === "problems")
      panel.bottomTab = v.bottomTab;
  }
  return { ...panel, restoreBottom: panel.bottomOpen, bottomAutoCollapsed: false };
}

let owner: string | undefined;
let switching = false;
let frameHeight: number | undefined;
let frameWidth: number | undefined;
export function observeFrameWidth(width?: number) {
  frameWidth = width;
}
export function observeFrameHeight(height?: number) {
  frameHeight = height;
}
const storage = createJSONStorage<ReturnType<typeof panelState>>(() => ({
  getItem: (name: string) => {
    try {
      return localStorage.getItem(name);
    } catch {
      return null;
    }
  },
  setItem: (name: string, value: string) => {
    if (switching) return;
    try {
      if (owner) writeWorkspace(owner, "panels", JSON.parse(value).state);
      else localStorage.setItem(name, value);
    } catch {
      /* Layout still works without storage. */
    }
  },
  removeItem: (name: string) => {
    try {
      localStorage.removeItem(name);
    } catch {
      /* Storage is optional. */
    }
  },
}));
export const useLayout = create<Layout>()(
  persist(
    (set, get) => ({
      listWidth: 260,
      listCollapsed: false,
      listAutoCollapsed: false,
      listShown: false,
      listCollapsedBefore: false,
      bottomOpen: false,
      bottomAutoCollapsed: false,
      restoreBottom: false,
      bottomTab: "terminal",
      bottomHeight: 260,
      // A hidden list always opens, even one the user collapsed before the frame narrowed.
      toggleList: () =>
        set((s) => ({
          listShown: false,
          ...(isListCollapsed(s) ? { listCollapsed: false, listAutoCollapsed: false } : { listCollapsed: true }),
        })),
      // Both look first: a `set` writes to storage even when nothing changes.
      showList: () => {
        const s = get();
        if (!isListCollapsed(s)) return;
        const narrow = autoCollapse(frameWidth ?? window.innerWidth, 0).list;
        set({
          listCollapsed: false,
          listAutoCollapsed: false,
          listShown: narrow,
          listCollapsedBefore: s.listCollapsed,
        });
      },
      settleList: () => {
        const { listShown, listCollapsedBefore } = get();
        if (listShown) set({ listShown: false, listAutoCollapsed: true, listCollapsed: listCollapsedBefore });
      },
      toggleBottom: () => set((s) => ({ bottomOpen: !s.bottomOpen, restoreBottom: false, bottomAutoCollapsed: false })),
      setBottomTab: (tab) => set({ bottomTab: tab, restoreBottom: false }),
      setListWidth: (px) => {
        if (Number.isFinite(px)) set({ listWidth: clampSize(px, 180, 480) });
      },
      setBottomHeight: (px) => {
        if (Number.isFinite(px)) set({ bottomHeight: clampSize(px, 120, 600) });
      },
    }),
    {
      name: "devbox.layout",
      storage,
      partialize: panelState,
      merge: (saved, current) => ({ ...current, ...readPanels(saved, panelState(current)) }),
    },
  ),
);
/** Bind once in the main window. Apply a switch before React mounts the next project's children. */
export function bindProjectPanels() {
  const unwatch = watchWorkspacePreference();
  let global = panelState(useLayout.getState());
  const apply = (panel: ReturnType<typeof readPanels>) => {
    if (panel.bottomOpen && autoCollapse(window.innerWidth, frameHeight ?? window.innerHeight).bottom) {
      panel.bottomOpen = false;
      panel.bottomAutoCollapsed = true;
    }
    switching = true;
    try {
      // A list `showList` holds open stays open and is still to be folded; its saved choice is the new project's.
      const { listShown } = useLayout.getState();
      useLayout.setState(
        listShown ? { ...panel, listCollapsed: false, listCollapsedBefore: panel.listCollapsed } : panel,
      );
    } finally {
      switching = false;
    }
  };
  const switchProject = () => {
    const next = useWorkspace.getState().enabled ? useCurrentProject.getState().id : undefined;
    if (next === owner) {
      if (!next && useLayout.getState().bottomOpen) useLayout.setState({ restoreBottom: true });
      return;
    }
    if (!owner) global = panelState(useLayout.getState());
    owner = next;
    apply(readPanels(next ? readWorkspace(next, "panels") : undefined, global));
  };
  switchProject();
  const off = useCurrentProject.subscribe((now, before) => {
    if (now.id !== before.id) switchProject();
  });
  const preference = useWorkspace.subscribe((now, before) => {
    if (now.enabled !== before.enabled) switchProject();
  });
  return () => {
    off();
    preference();
    unwatch();
    if (owner) {
      owner = undefined;
      apply(readPanels(undefined, global));
    }
  };
}

export function autoCollapse(width: number, height: number) {
  return { list: width < 1100, bottom: height < 760 };
}
