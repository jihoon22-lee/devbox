import { activePane } from "./layout";
import { requestFocus } from "./open";
import { useWorkbench } from "./store";
import { targetKey } from "./target";

/** The areas F6 goes through, each marked with `data-region`. */
export type Region = "list" | "tabs" | "pane" | "bottom";
const ORDER: readonly Region[] = ["list", "tabs", "pane", "bottom"];

const FOCUSABLE = 'input, textarea, select, button, a[href], [tabindex], [contenteditable="true"]';

/** Where the focus was last in each area, and which area had it last. */
const held = new Map<Region, HTMLElement>();
let last: Region | undefined;

const regionOf = (node: Element | null) =>
  node?.closest("[data-region]")?.getAttribute("data-region") as Region | undefined;

export const inRegion = (region: Region): boolean => regionOf(document.activeElement) === region;

export function watchRegions(): () => void {
  const record = ({ target }: FocusEvent) => {
    if (!(target instanceof HTMLElement)) return;
    const region = regionOf(target);
    if (!region) return;
    held.set(region, target);
    last = region;
  };
  window.addEventListener("focusin", record, true);
  return () => window.removeEventListener("focusin", record, true);
}

/** Where the user is. A palette has the focus while its command runs: then where they were before it. */
export function regionInUse(): Region | undefined {
  return regionOf(document.activeElement) ?? (document.activeElement?.closest('[role="dialog"]') ? last : undefined);
}

/**
 * Whether the element took the focus. A disabled or hidden one does not. One that a palette takes back
 * at once did: the palette hands it over when it closes.
 */
function took(node: HTMLElement): boolean {
  let focused = false;
  const note = () => {
    focused = true;
  };
  node.addEventListener("focus", note);
  node.focus({ preventScroll: true });
  node.removeEventListener("focus", note);
  return focused || document.activeElement === node;
}

/** Gives the area the focus; `false` when there is nothing to go to. */
function enter(region: Region): boolean {
  const { layout } = useWorkbench.getState();
  if (region === "pane") {
    const pane = activePane(layout);
    if (pane) requestFocus(targetKey(pane));
    return !!pane;
  }
  const area = document.querySelector<HTMLElement>(`[data-region="${region}"]`);
  // A folded list is inert.
  if (!area || area.closest("[inert]")) return false;
  if (region === "tabs") {
    const tab = area.querySelector<HTMLElement>(`[data-tab-id="${layout.active}"]`);
    return !!tab && took(tab);
  }
  const usable = (item: HTMLElement) =>
    !item.matches(':disabled, [role="separator"]') && !item.closest("[inert], [hidden]");
  const before = held.get(region);
  if (before && area.contains(before) && usable(before) && took(before)) return true;
  const first = [...area.querySelectorAll<HTMLElement>(FOCUSABLE)].find(
    (item) => item.tabIndex >= 0 && usable(item) && took(item),
  );
  return !!first || took(area);
}

/** The next or the previous area that has something. */
export function focusRegion(step: 1 | -1): void {
  // A palette has the focus while its command runs: go on from where the user was.
  const from =
    regionOf(document.activeElement) ?? (document.activeElement?.closest('[role="dialog"]') ? last : undefined);
  const start = from ? ORDER.indexOf(from) : step > 0 ? -1 : ORDER.length;
  for (let count = 1; count <= ORDER.length; count++) {
    const region = ORDER[(start + step * count + ORDER.length * 2) % ORDER.length]!;
    if (enter(region)) return;
  }
}
