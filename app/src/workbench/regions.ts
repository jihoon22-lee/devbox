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
  let node: HTMLElement | undefined;
  if (region === "tabs") node = area.querySelector<HTMLElement>(`[data-tab-id="${layout.active}"]`) ?? undefined;
  else {
    const before = held.get(region);
    node =
      before && area.contains(before)
        ? before
        : ([...area.querySelectorAll<HTMLElement>(FOCUSABLE)].find(
            (item) =>
              item.tabIndex >= 0 &&
              !item.matches(':disabled, [role="separator"]') &&
              !item.closest("[inert], [hidden]"),
          ) ?? area);
  }
  node?.focus({ preventScroll: true });
  return !!node;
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
