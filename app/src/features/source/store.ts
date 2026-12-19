import { create } from "zustand";
import type { DocKey } from "../../rpc/gen/rpc";
import { movedKey } from "../documents/effects";
import type { CloseChoice, Doc } from "../documents/machine";
import { keyId } from "../documents/offlineJournal";
import { needsCloseChoice, useDocuments } from "../documents/store";
import { useWorkspace } from "../projects/workspace";
import { type CodeLocation, toDocKey, validCodeKey } from "./editor/location";
import type { FilePosition } from "./editor/position";
import { emptyTabs, reduceTabs, type TabEvent, type Tabs } from "./editor/tabs";
import { readFileTabs, saveFileTabs } from "./editor/workspace";

const blank = emptyTabs();
type SourceEvent = Exclude<TabEvent, { type: "activate" }> | { type: "activate"; root: string; id: string };
interface SourceState {
  layouts: ReadonlyMap<string, Tabs>;
  recent: DocKey[];
  locations: Record<string, CodeLocation & { request: number }>;
  reveal?: { root: string; path?: string };
  quickOpen: boolean;
  resume(root: string): void;
  send(event: SourceEvent): void;
  open(key: DocKey, options?: { pinned?: boolean; location?: CodeLocation; reveal?: boolean }): Promise<void>;
  close(key: DocKey, choice?: CloseChoice, shown?: Doc): Promise<boolean>;
}
export function projectTabs(state: SourceState, root: string): Tabs {
  return state.layouts.get(root) ?? blank;
}
function recentFiles(): DocKey[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem("devbox.source.recent") ?? "[]");
    return Array.isArray(value) ? value.filter(validCodeKey).slice(0, 100).map(toDocKey) : [];
  } catch {
    return [];
  }
}
let sequence = 0;
let opening = Promise.resolve();
let mainWindow = false;
// These values change on almost every keystroke. Keep them outside reactive
// state and coalesce storage writes, including scroll events from both panes.
const views = new Map<string, FilePosition>();
const presented = new Map<string, string>();
const pending = new Set<string>();
let timer: ReturnType<typeof setTimeout> | undefined;
function flushViews() {
  clearTimeout(timer);
  timer = undefined;
  // Another window can remove the record before the project refresh reaches us.
  for (const root of pending) saveFileTabs(root, projectTabs(useSource.getState(), root), views, "update");
  pending.clear();
}
function tabFor(key: DocKey) {
  if (!mainWindow) return;
  return useSource
    .getState()
    .layouts.get(key.root)
    ?.tabs.find((t) => t.key.path === key.path);
}
export function editorPosition(key: DocKey, instance: string) {
  const tab = tabFor(key);
  if (!tab) return;
  const live = views.get(tab.id);
  const initial = presented.get(tab.id) !== instance;
  presented.set(tab.id, instance);
  return { value: live ?? tab.view, initial };
}
export function recordPosition(key: DocKey, change: Partial<FilePosition>) {
  const tab = tabFor(key);
  if (!tab || useDocuments.getState().windowClosing) return;
  const prior = views.get(tab.id) ?? tab.view;
  const next = { head: 0, top: 0, left: 0, ...prior, ...change };
  views.set(tab.id, next);
  if (next.head === (prior?.head ?? 0) && next.top === (prior?.top ?? 0) && next.left === (prior?.left ?? 0)) return;
  pending.add(key.root);
  timer ??= setTimeout(flushViews, 300);
}
export function consumedLocation(id: string, request: number) {
  const current = useSource.getState().locations;
  if (current[id]?.request !== request) return;
  const { [id]: _applied, ...locations } = current;
  useSource.setState({ locations });
}
export function bindSourceWorkspace() {
  mainWindow = true;
  const off = useWorkspace.subscribe((now, before) => {
    if (now.enabled === before.enabled) return;
    pending.clear();
    if (!now.enabled || now.unavailable || useDocuments.getState().windowClosing) return;
    // Only explicit opt-in can seed records for tabs that remained open while disabled.
    for (const [root, layout] of useSource.getState().layouts) saveFileTabs(root, layout, views);
  });
  const hidden = () => {
    if (document.hidden) flushViews();
  };
  window.addEventListener("pagehide", flushViews);
  document.addEventListener("visibilitychange", hidden);
  return () => {
    off();
    window.removeEventListener("pagehide", flushViews);
    document.removeEventListener("visibilitychange", hidden);
    flushViews();
    views.clear();
    presented.clear();
    mainWindow = false;
  };
}
export const useSource = create<SourceState>((set, get) => ({
  layouts: new Map(),
  recent: recentFiles(),
  locations: {},
  quickOpen: false,
  resume(root) {
    if (!mainWindow || get().layouts.has(root) || useDocuments.getState().windowClosing) return;
    const layout = readFileTabs(root);
    if (layout.tabs.length) set({ layouts: new Map(get().layouts).set(root, layout) });
  },
  send(event) {
    const root = event.type === "activate" ? event.root : event.type === "rename" ? event.from.root : event.key.root;
    if (!root.startsWith("project:") || (event.type === "rename" && event.to.root !== root)) return;
    if (event.type === "open" || event.type === "rename") get().resume(root);
    const current = projectTabs(get(), root);
    if (!current.tabs.length && event.type !== "open" && event.type !== "rename") return;
    const layout = reduceTabs(current, event);
    if (layout === current) return;
    const layouts = new Map(get().layouts);
    if (layout.tabs.length) layouts.set(root, layout);
    else layouts.delete(root);
    const discarded = new Set<string>();
    if (event.type === "closed" || event.type === "open" || event.type === "rename") {
      const remaining = new Set(layout.tabs.map((t) => t.id));
      for (const tab of current.tabs)
        if (!remaining.has(tab.id)) {
          views.delete(tab.id);
          presented.delete(tab.id);
          discarded.add(keyId(tab.key));
        }
    }
    if (mainWindow && !useDocuments.getState().windowClosing && (current.tabs.length || layout.tabs.length)) {
      pending.delete(root);
      saveFileTabs(root, layout, views);
    }
    const pendingLocations = discarded.size
      ? Object.fromEntries(Object.entries(get().locations).filter(([id]) => !discarded.has(id)))
      : get().locations;
    if (event.type !== "rename") {
      set({ layouts, locations: pendingLocations });
      return;
    }
    const recent = get().recent.map((key) => movedKey(key, event.from, event.to) ?? key);
    const locations = Object.fromEntries(
      Object.entries(pendingLocations).map(([id, value]) => {
        const [root, path] = JSON.parse(id) as [string, string];
        const key = movedKey({ root, path }, event.from, event.to);
        return [key ? keyId(key) : id, value];
      }),
    );
    set({ layouts, recent, locations });
    try {
      localStorage.setItem("devbox.source.recent", JSON.stringify(recent));
    } catch {
      /* Memory state remains current. */
    }
  },
  open(file, options = {}) {
    // A panel choice can supersede this request while the previous preview is closing.
    const request = options.reveal ? { root: file.root } : undefined;
    if (request) set({ reveal: request });
    const run = async () => {
      if (!validCodeKey(file)) throw new Error("파일 경로가 올바르지 않습니다.");
      const key = toDocKey(file);
      if (useDocuments.getState().windowClosing) return;
      get().resume(key.root);
      const current = projectTabs(get(), key.root);
      const existing = current.tabs.find((t) => keyId(t.key) === keyId(key));
      if (!existing) {
        const preview = current.tabs.find((t) => t.group === current.group && !t.pinned);
        if (preview) {
          const doc = useDocuments.getState().find(preview.key);
          if (doc && needsCloseChoice(doc)) get().send({ type: "pin", key: preview.key });
          else if (!(await useDocuments.getState().closeSafely(preview.key)))
            get().send({ type: "pin", key: preview.key });
        }
      }
      if (useDocuments.getState().windowClosing) return;
      // A retained URL can target a restored tab. Activate it without bypassing
      // the file check or claiming a path that has since been removed.
      if (!existing?.restored) useDocuments.getState().open(key, { kind: "code" });
      const recheck = existing?.restored && !useDocuments.getState().find(key);
      get().send({ type: "open", key, pinned: options.pinned, recheck });
      const recent = [key, ...get().recent.filter((known) => keyId(known) !== keyId(key))].slice(0, 100);
      const location = options.location;
      set({
        recent,
        ...(request && get().reveal === request ? { reveal: key } : {}),
        ...(location ? { locations: { ...get().locations, [keyId(key)]: { ...location, request: ++sequence } } } : {}),
      });
      try {
        localStorage.setItem("devbox.source.recent", JSON.stringify(recent));
      } catch {
        /* Still kept in memory. */
      }
    };
    const next = opening.then(run, run);
    opening = next.catch(() => {});
    if (!request) return next;
    return next.finally(() => {
      if (get().reveal === request) set({ reveal: undefined });
    });
  },
  async close(key, choice, shown) {
    if (!(await useDocuments.getState().closeSafely(key, choice, shown))) return false;
    get().send({ type: "closed", key });
    return true;
  },
}));
/** Mounted once per window alongside the existing NotesSession; never reconnect the document store twice. */
export function syncDocumentTabs() {
  return useDocuments.subscribe((now, before) => {
    if (now.windowClosing && !before.windowClosing) flushViews();
    for (const doc of Object.values(now.docs)) {
      const old = before.docs[doc.id];
      if (old && keyId(old.key) !== keyId(doc.key))
        useSource.getState().send({ type: "rename", from: old.key, to: doc.key });
      if (needsCloseChoice(doc)) useSource.getState().send({ type: "pin", key: doc.key });
    }
    if (!now.windowClosing)
      for (const doc of Object.values(before.docs))
        if (!now.docs[doc.id]) useSource.getState().send({ type: "closed", key: doc.key });
  });
}
