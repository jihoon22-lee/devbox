import { type Target, targetKey } from "./target";

export type Dir = "row" | "column";
export type Edge = "left" | "right" | "up" | "down";
export type Pane =
  | { kind: "leaf"; id: number; target: Target }
  | { kind: "split"; dir: Dir; ratio: number; a: Pane; b: Pane };
export interface Tab {
  id: string;
  root: Pane;
  /** The `targetKey` of a pane in this tab. */
  focused: string;
  pinned?: boolean;
  preview?: boolean;
}
export interface Layout {
  tabs: Tab[];
  active?: string;
  /** Every tab ID, the most recently used first. */
  recent: string[];
}
export type Refusal = "tabs" | "panes";
export const LIMITS = { tabs: 64, depth: 16, panes: 128 } as const;
export const emptyLayout = (): Layout => ({ tabs: [], recent: [] });

type Leaf = Extract<Pane, { kind: "leaf" }>;
// The screen tells panes apart by this number. It is never used twice and never saved.
let lastPane = 0;
export const newLeaf = (target: Target): Leaf => ({ kind: "leaf", id: ++lastPane, target });
const newTab = (leaf: Leaf): Tab => ({ id: crypto.randomUUID(), root: leaf, focused: targetKey(leaf.target) });

function leaves(pane: Pane): Leaf[] {
  return pane.kind === "leaf" ? [pane] : [...leaves(pane.a), ...leaves(pane.b)];
}
export function targetsIn(root: Pane): Target[] {
  return leaves(root).map((leaf) => leaf.target);
}
const leafIn = (pane: Pane, key: string) => leaves(pane).find((leaf) => targetKey(leaf.target) === key);
const tabWith = (layout: Layout, key: string) => layout.tabs.find((tab) => leafIn(tab.root, key));

/** The IDs of the panes of a tree. */
export const paneIds = (root: Pane) => leaves(root).map((leaf) => leaf.id);

export function findPane(layout: Layout, key: string): { tab: Tab; id: number; target: Target } | undefined {
  for (const tab of layout.tabs) {
    const leaf = leafIn(tab.root, key);
    if (leaf) return { tab, id: leaf.id, target: leaf.target };
  }
}
const activeTab = (layout: Layout) => layout.tabs.find((tab) => tab.id === layout.active);
export function activePane(layout: Layout): Target | undefined {
  const tab = activeTab(layout);
  return tab && leafIn(tab.root, tab.focused)?.target;
}

/** Changes leaves; `null` removes one and its sibling takes the place. Untouched subtrees stay the same objects. */
function mapLeaves(pane: Pane, change: (leaf: Leaf) => Pane | null): Pane | null {
  if (pane.kind === "leaf") return change(pane);
  const a = mapLeaves(pane.a, change);
  const b = mapLeaves(pane.b, change);
  if (a && b) return a === pane.a && b === pane.b ? pane : { ...pane, a, b };
  return a ?? b;
}
const replaceLeaf = (root: Pane, key: string, change: (leaf: Leaf) => Pane): Pane =>
  mapLeaves(root, (leaf) => (targetKey(leaf.target) === key ? change(leaf) : leaf))!;
const without = (root: Pane, key: string) => mapLeaves(root, (leaf) => (targetKey(leaf.target) === key ? null : leaf));

/** The pane that gets the focus when `key` closes: the nearest one of the other side. */
function successor(pane: Pane, key: string): string | undefined {
  if (pane.kind === "leaf") return;
  if (pane.a.kind === "leaf" && targetKey(pane.a.target) === key) return targetKey(leaves(pane.b)[0]!.target);
  if (pane.b.kind === "leaf" && targetKey(pane.b.target) === key) return targetKey(leaves(pane.a).at(-1)!.target);
  return successor(pane.a, key) ?? successor(pane.b, key);
}
/** The tab without the pane `key`, or nothing when that was its last one. */
function closeIn(tab: Tab, key: string): Tab | undefined {
  const root = without(tab.root, key);
  if (!root) return;
  return { ...tab, root, focused: tab.focused === key ? successor(tab.root, key)! : tab.focused };
}

/** A preview tab the user did something with is an ordinary tab. */
function normal(tab: Tab): Tab {
  if (!tab.preview) return tab;
  const { preview: _, ...rest } = tab;
  return rest;
}
const replaceTab = (layout: Layout, old: Tab, next: Tab): Layout =>
  old === next ? layout : { ...layout, tabs: layout.tabs.map((tab) => (tab === old ? next : tab)) };

/** Puts `tabs` in place and repairs `recent` and `active`. New tabs count as the least recently used. */
function settle(layout: Layout, tabs: Tab[]): Layout {
  const ids = new Set(tabs.map((tab) => tab.id));
  const recent = layout.recent.filter((id) => ids.has(id));
  for (const id of ids) if (!recent.includes(id)) recent.push(id);
  const active = layout.active && ids.has(layout.active) ? layout.active : recent[0];
  return active ? { tabs, active, recent } : { tabs, recent };
}

function fit(layout: Layout): Layout | Refusal {
  if (layout.tabs.length > LIMITS.tabs) return "tabs";
  const depth = (pane: Pane): number => (pane.kind === "leaf" ? 0 : 1 + Math.max(depth(pane.a), depth(pane.b)));
  const panes = layout.tabs.reduce((sum, tab) => sum + leaves(tab.root).length, 0);
  return panes > LIMITS.panes || layout.tabs.some((tab) => depth(tab.root) > LIMITS.depth) ? "panes" : layout;
}

export function activateTab(layout: Layout, id: string, keepRecent = false): Layout {
  if (!layout.tabs.some((tab) => tab.id === id)) return layout;
  if (layout.active === id && (keepRecent || layout.recent[0] === id)) return layout;
  const recent = keepRecent ? layout.recent : [id, ...layout.recent.filter((other) => other !== id)];
  return { ...layout, active: id, recent };
}

export function focusPane(layout: Layout, key: string, keepRecent = false): Layout {
  const tab = tabWith(layout, key);
  if (!tab) return layout;
  const next = replaceTab(layout, tab, tab.focused === key ? tab : { ...tab, focused: key });
  return activateTab(next, tab.id, keepRecent);
}

const dirOf = (edge: Edge): Dir => (edge === "left" || edge === "right" ? "row" : "column");
const before = (edge: Edge) => edge === "left" || edge === "up";
/** `added` on the `edge` side of the pane `beside`. */
function attach(root: Pane, beside: string, added: Pane, edge: Edge): Pane {
  return replaceLeaf(root, beside, (leaf) => {
    const [a, b] = before(edge) ? [added, leaf] : [leaf, added];
    return { kind: "split", dir: dirOf(edge), ratio: 0.5, a, b };
  });
}
/** Whether the two panes already share a split the way a move would make them. */
function adjacent(pane: Pane, key: string, beside: string, edge: Edge): boolean {
  if (pane.kind === "leaf") return false;
  const [first, second] = before(edge) ? [key, beside] : [beside, key];
  const is = (side: Pane, wanted: string) => side.kind === "leaf" && targetKey(side.target) === wanted;
  if (pane.dir === dirOf(edge) && is(pane.a, first) && is(pane.b, second)) return true;
  return adjacent(pane.a, key, beside, edge) || adjacent(pane.b, key, beside, edge);
}
/** Moves the pane `key` next to `beside` without choosing what has the focus. Both must exist and differ. */
function relocate(layout: Layout, key: string, beside: string, edge: Edge): Layout {
  const source = tabWith(layout, key)!;
  const target = tabWith(layout, beside)!;
  if (adjacent(target.root, key, beside, edge)) return layout;
  const leaf = leafIn(source.root, key)!;
  const tabs = layout.tabs.flatMap((tab) => {
    if (tab === target) {
      const root = source === target ? without(tab.root, key)! : tab.root;
      return [normal({ ...tab, root: attach(root, beside, leaf, edge) })];
    }
    if (tab !== source) return [tab];
    const rest = closeIn(tab, key);
    return rest ? [normal(rest)] : [];
  });
  return settle(layout, tabs);
}

export interface OpenOptions {
  place: "tab" | "preview" | "right" | "down";
  show: boolean;
  beside?: string;
  fill?: boolean;
}

/** Puts `target` into the focused empty pane `hole`, moving its pane there if it is open already. */
function fillPane(layout: Layout, hole: string, target: Target, show: boolean): Layout {
  const key = targetKey(target);
  const source = tabWith(layout, key);
  const leaf = source ? leafIn(source.root, key)! : newLeaf(target);
  const host = activeTab(layout)!;
  const tabs = layout.tabs.flatMap((tab) => {
    const rest = tab === source ? closeIn(tab, key) : tab;
    if (tab !== host) return rest ? [rest] : [];
    return [normal({ ...rest!, root: replaceLeaf(rest!.root, hole, () => leaf), focused: key })];
  });
  const next = settle(layout, tabs);
  return show ? focusPane(next, key) : next;
}

/** A target that is open already is not opened twice. */
function reopen(layout: Layout, key: string, { place, show, beside }: OpenOptions): Layout | Refusal {
  const tab = tabWith(layout, key)!;
  if (place === "right" || place === "down") {
    const anchor = beside ?? activeTab(layout)?.focused;
    if (anchor && anchor !== key && tabWith(layout, anchor)) {
      const moved = relocate(layout, key, anchor, place === "right" ? "right" : "down");
      // Taking the only pane of the active tab would change what is on the screen.
      if (!show && moved.active !== layout.active) return layout;
      return fit(show ? focusPane(moved, key) : moved);
    }
    if (anchor === key) return show ? focusPane(layout, key) : layout;
  }
  const kept = place === "preview" ? layout : replaceTab(layout, tab, normal(tab));
  return show ? focusPane(kept, key) : kept;
}

export function openPane(layout: Layout, target: Target, options: OpenOptions): Layout | Refusal {
  const { place, show, beside, fill } = options;
  const key = targetKey(target);
  const host = activeTab(layout);
  const split = place === "right" || place === "down";
  if (fill && !split && target.kind !== "empty" && host && leafIn(host.root, host.focused)?.target.kind === "empty")
    return fillPane(layout, host.focused, target, show);
  if (tabWith(layout, key)) return reopen(layout, key, options);

  const reveal = (next: Layout) => fit(show ? focusPane(next, key) : next);
  if (split) {
    const anchor = beside ?? host?.focused;
    const tab = anchor ? tabWith(layout, anchor) : undefined;
    if (anchor && tab) {
      const root = attach(tab.root, anchor, newLeaf(target), place === "right" ? "right" : "down");
      return reveal(replaceTab(layout, tab, normal({ ...tab, root })));
    }
  }
  const old = place === "preview" ? layout.tabs.find((tab) => tab.preview) : undefined;
  // A preview tab the user is looking at is not replaced behind their back.
  const keepShown = !show && !!old && old.id === layout.active;
  if (old && !keepShown) return reveal(replaceTab(layout, old, { ...old, root: newLeaf(target), focused: key }));
  const made = newTab(newLeaf(target));
  const added = place === "preview" && !keepShown ? { ...made, preview: true } : made;
  return reveal(settle(layout, [...layout.tabs, added]));
}

export function movePane(layout: Layout, key: string, beside: string, edge: Edge): Layout | Refusal {
  if (key === beside || !tabWith(layout, key) || !tabWith(layout, beside)) return layout;
  return fit(focusPane(relocate(layout, key, beside, edge), key));
}

const pinnedCount = (tabs: Tab[]) => tabs.filter((tab) => tab.pinned).length;

export function moveTab(layout: Layout, id: string, index: number): Layout {
  const from = layout.tabs.findIndex((tab) => tab.id === id);
  const tab = layout.tabs[from];
  if (!tab) return layout;
  const pinned = pinnedCount(layout.tabs);
  const [first, last] = tab.pinned ? [0, pinned - 1] : [pinned, layout.tabs.length - 1];
  const to = Math.max(first, Math.min(last, index));
  if (to === from) return layout;
  const tabs = layout.tabs.filter((other) => other !== tab);
  tabs.splice(to, 0, normal(tab));
  return { ...layout, tabs };
}

/** The pane `key` becomes a tab of its own, at `index` or at the end. */
export function detachPane(layout: Layout, key: string, index?: number): Layout | Refusal {
  const source = tabWith(layout, key);
  if (!source) return layout;
  const rest = closeIn(source, key);
  if (!rest) return index === undefined ? layout : moveTab(layout, source.id, index);
  const made = newTab(leafIn(source.root, key)!);
  const tabs = layout.tabs.map((tab) => (tab === source ? normal(rest) : tab));
  tabs.push(made);
  const next = activateTab(settle(layout, tabs), made.id);
  return fit(index === undefined ? next : moveTab(next, made.id, index));
}

/** All panes of the tab `id`, as they are split, beside the pane `beside`. */
export function mergeTab(layout: Layout, id: string, beside: string, edge: Edge): Layout | Refusal {
  const source = layout.tabs.find((tab) => tab.id === id);
  const target = tabWith(layout, beside);
  if (!source || !target || source === target) return layout;
  const merged = normal({ ...target, root: attach(target.root, beside, source.root, edge), focused: source.focused });
  const tabs = layout.tabs.flatMap((tab) => (tab === source ? [] : [tab === target ? merged : tab]));
  return fit(activateTab(settle(layout, tabs), target.id));
}

export function pinTab(layout: Layout, id: string, pinned: boolean): Layout {
  const tab = layout.tabs.find((tab) => tab.id === id);
  if (!tab || !!tab.pinned === pinned) return layout;
  const { pinned: _, ...rest } = tab;
  const tabs = layout.tabs.filter((other) => other !== tab);
  // The end of the pinned group is also the start of the others.
  tabs.splice(pinnedCount(tabs), 0, pinned ? { ...normal(rest), pinned } : rest);
  return { ...layout, tabs };
}

export function keepTab(layout: Layout, id: string): Layout {
  const tab = layout.tabs.find((tab) => tab.id === id);
  return tab ? replaceTab(layout, tab, normal(tab)) : layout;
}

export function closePane(layout: Layout, key: string): Layout {
  const source = tabWith(layout, key);
  if (!source) return layout;
  const rest = closeIn(source, key);
  return settle(
    layout,
    layout.tabs.flatMap((tab) => (tab !== source ? [tab] : rest ? [rest] : [])),
  );
}

/** Changes only what the pane shows. Another pane that already shows `target` closes. */
export function retarget(layout: Layout, key: string, target: Target): Layout {
  const next = targetKey(target);
  if (next === key || !tabWith(layout, key)) return layout;
  // The user was looking at the pane that closes here, so the focus follows the target to its new pane.
  const shown = activePane(layout);
  const wasShown = !!shown && targetKey(shown) === next;
  const cleared = closePane(layout, next);
  const tab = tabWith(cleared, key)!;
  const root = replaceLeaf(tab.root, key, (leaf) => ({ ...leaf, target }));
  const changed = replaceTab(cleared, tab, { ...tab, root, focused: tab.focused === key ? next : tab.focused });
  return wasShown ? focusPane(changed, next) : changed;
}

export function prune(layout: Layout, keep: (target: Target) => boolean): Layout {
  return layout.tabs
    .flatMap((tab) => targetsIn(tab.root))
    .filter((target) => !keep(target))
    .map(targetKey)
    .reduce(closePane, layout);
}

export const clampRatio = (ratio: number) => (Number.isFinite(ratio) ? Math.max(0.15, Math.min(0.85, ratio)) : 0.5);

export function setRatio(layout: Layout, tabId: string, path: ("a" | "b")[], ratio: number): Layout {
  const walk = (pane: Pane, rest: ("a" | "b")[]): Pane => {
    if (pane.kind === "leaf") return pane;
    const [head, ...tail] = rest;
    if (!head) return pane.ratio === clampRatio(ratio) ? pane : { ...pane, ratio: clampRatio(ratio) };
    const child = walk(pane[head], tail);
    return child === pane[head] ? pane : { ...pane, [head]: child };
  };
  const tab = layout.tabs.find((tab) => tab.id === tabId);
  if (!tab) return layout;
  const root = walk(tab.root, path);
  return root === tab.root ? layout : replaceTab(layout, tab, { ...tab, root });
}
