import { create } from "zustand";
import { activeSource, type StartSource } from "../shell/startSource";
import type { MenuItem } from "../ui";
import { KINDS, type PaneKind, type PaneKinds } from "./kinds";
import {
  activePane,
  detachPane,
  type Edge,
  findPane,
  type Layout,
  mergeTab,
  movePane,
  moveTab,
  pinTab,
  targetsIn,
} from "./layout";
import { changeOrWarn, closeTargets, openTarget, requestFocus } from "./open";
import { changeLayout, useWorkbench } from "./store";
import { type Target, targetKey } from "./target";

/** A whole tab, or one pane. */
export type Moved = { tab: string } | { pane: string };
export type Place = { index: number } | { beside: string; edge: Edge };

/** The dialog that moves a tab or a pane. `what` stays while it closes, for its title. */
export const useMoveDialog = create<{ open: boolean; what?: Moved; to?: string; edge: Edge }>(() => ({
  open: false,
  edge: "right",
}));

const now = () => useWorkbench.getState().layout;

/** The layout after `what` is put at `place`, or the reason it cannot be. */
export function moved(layout: Layout, what: Moved, place: Place): ReturnType<typeof mergeTab> {
  if ("index" in place)
    return "tab" in what ? moveTab(layout, what.tab, place.index) : detachPane(layout, what.pane, place.index);
  return "tab" in what
    ? mergeTab(layout, what.tab, place.beside, place.edge)
    : movePane(layout, what.pane, place.beside, place.edge);
}

/** Moves, and gives a pane that went elsewhere the focus. A tab that only changes its place in the row does not. */
export function moveTo(what: Moved, place: Place): void {
  const before = now();
  const key = "pane" in what ? what.pane : before.tabs.find((tab) => tab.id === what.tab)?.focused;
  if (!key || !changeOrWarn((layout) => moved(layout, what, place)) || now() === before) return;
  if ("pane" in what || "beside" in place) requestFocus(key);
}

const sources = new Map<string, StartSource>();
/** The start folder an empty pane made by a split hands on. Kept in memory only. */
export const sourceOfEmpty = (id: string): StartSource | undefined => sources.get(id);

export function splitPane(key: string, place: "right" | "down", kinds: PaneKinds = KINDS): void {
  const pane = findPane(now(), key);
  if (!pane) return;
  const kind = kinds[pane.target.kind] as PaneKind<Target["kind"]> | undefined;
  if (kind?.split) return kind.split(pane.target, place);
  const id = crypto.randomUUID();
  // Read before the new pane takes over, and in place before it is drawn.
  const source = activeSource();
  if (source) sources.set(id, source);
  if (!openTarget({ kind: "empty", id }, { place, beside: key })) sources.delete(id);
}

/** Every item runs after the menu has closed, so that the focus it gives back does not win. */
const item = (label: string, onSelect: () => void, disabled = false): MenuItem => ({
  label,
  onSelect,
  disabled,
  afterClose: true,
});

const pinItem = (tab: Layout["tabs"][number]) =>
  item(tab.pinned ? "고정 해제" : "고정", () => changeLayout((layout) => pinTab(layout, tab.id, !tab.pinned)));

const splitItems = (key: string, kinds: PaneKinds) => [
  item("오른쪽 분할", () => splitPane(key, "right", kinds)),
  item("아래 분할", () => splitPane(key, "down", kinds)),
];

const openMoveDialog = (what: Moved) => useMoveDialog.setState({ open: true, what, to: undefined, edge: "right" });

function popoutItems(target: Target, kinds: PaneKinds): MenuItem[] {
  const kind = kinds[target.kind] as PaneKind<Target["kind"]> | undefined;
  return kind?.popout ? [item("새 창으로", () => void kind.popout!(target))] : [];
}

/** Closing a tab from its own button leaves the focus nowhere: the tab that is active now takes it. */
function closeTab(keys: string[]): void {
  const fromRow = !!document.activeElement?.matches("[data-tab-id]");
  void closeTargets(keys).then((closed) => {
    if (!closed || !fromRow) return;
    document.querySelector<HTMLElement>(`[data-tab-id="${now().active}"]`)?.focus();
  });
}

export function tabMenu(tabId: string, kinds: PaneKinds = KINDS): MenuItem[] {
  const layout = now();
  const index = layout.tabs.findIndex((tab) => tab.id === tabId);
  const tab = layout.tabs[index];
  if (!tab) return [];
  const targets = targetsIn(tab.root);
  const shift = (by: number) => () => moveTo({ tab: tabId }, { index: index + by });
  return [
    pinItem(tab),
    item("왼쪽으로 옮기기", shift(-1), moveTab(layout, tabId, index - 1) === layout),
    item("오른쪽으로 옮기기", shift(1), moveTab(layout, tabId, index + 1) === layout),
    item("다른 탭에 합치기…", () => openMoveDialog({ tab: tabId }), layout.tabs.length < 2),
    ...splitItems(tab.focused, kinds),
    ...(targets.length === 1 ? popoutItems(targets[0]!, kinds) : []),
    item("닫기", () => closeTab(targets.map(targetKey))),
  ];
}

export function paneMenu(key: string, kinds: PaneKinds = KINDS): MenuItem[] {
  const layout = now();
  const pane = findPane(layout, key);
  if (!pane) return [];
  const alone = pane.tab.root.kind === "leaf";
  return [
    pinItem(pane.tab),
    item("칸 옮기기…", () => openMoveDialog({ pane: key }), alone && layout.tabs.length < 2),
    ...splitItems(key, kinds),
    item(
      "새 탭으로 빼기",
      () => {
        if (changeOrWarn((next) => detachPane(next, key))) requestFocus(key);
      },
      alone,
    ),
    ...popoutItems(pane.target, kinds),
    item("칸 닫기", () => void closeTargets([key])),
  ];
}

/** The three items a row of a list puts in its menu. */
export function openItems(target: Target): MenuItem[] {
  const active = activePane(now());
  const here = !!active && targetKey(active) === targetKey(target);
  return [
    item("새 탭에서 열기", () => openTarget(target)),
    item("현재 칸 오른쪽으로", () => openTarget(target, { place: "right" }), here),
    item("현재 칸 아래로", () => openTarget(target, { place: "down" }), here),
  ];
}

/** A row's press: once opens a preview tab and keeps the focus in the list, twice keeps the tab and goes there. */
export function rowOpener(target: Target): { onClick(): void; onDoubleClick(): void } {
  return {
    onClick: () => void openTarget(target, { place: "preview", show: "visible" }),
    onDoubleClick: () => void openTarget(target),
  };
}
