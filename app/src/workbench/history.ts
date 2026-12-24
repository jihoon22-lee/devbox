import { type AnyRouter, deepEqual, type RouterHistory } from "@tanstack/react-router";
import { useLayout } from "../shell/layout";
import { currentSection as listSection } from "../shell/router";
import { activePane, findPane, focusPane, type Layout } from "./layout";
import { applyLink, readLink } from "./links";
import { requestFocus } from "./open";
import { changeLayout, useWorkbench } from "./store";
import { targetKey } from "./target";

declare module "@tanstack/react-router" {
  interface HistoryState {
    /** The `targetKey` of the pane that was active in this entry. */
    pane?: string;
  }
}

let bound: AnyRouter | undefined;
let quiet = false;
/** Where the focus went since an entry was made. An entry's own state cannot be changed for that. */
const memory = new Map<string, string>();

/** A change of the layout that the history must not record by itself. */
export function quietly<T>(run: () => T): T {
  const was = quiet;
  quiet = true;
  try {
    return run();
  } finally {
    quiet = was;
  }
}

export const sectionOf = (pathname: string) => `/${pathname.split("/")[1] ?? ""}`;
/** The section of the address, also while the router still loads it. */
export function currentSection(): string | undefined {
  return bound && sectionOf(bound.history.location.pathname);
}

function activeKey(): string | undefined {
  const target = activePane(useWorkbench.getState().layout);
  return target && targetKey(target);
}
const entryKey = (router: AnyRouter) => router.history.location.state.__TSR_key ?? "";
const entryPane = (router: AnyRouter) => memory.get(entryKey(router)) ?? router.history.location.state.pane;

/** Adds an entry at the same address when the user is in another pane than this entry's. */
export function recordPane(): void {
  if (!bound || quiet) return;
  const pane = activeKey();
  if (pane && pane !== entryPane(bound)) bound.history.push(bound.history.location.href, { pane });
}

/**
 * Whether the plain address of the section would show what is shown now. The addresses as text do not tell:
 * a route's search defaults and the order of the parameters differ, so what the route reads from them counts.
 */
function alreadyShown(router: AnyRouter, path: string): boolean {
  const read = (location: AnyRouter["latestLocation"]) => router.matchRoutes(location).at(-1)?.search;
  const plain = router.buildLocation({ to: path });
  return router.latestLocation.pathname === plain.pathname && deepEqual(read(router.latestLocation), read(plain));
}

/** Goes to a section and leaves a folded list folded: for a caller that opens a target there. */
export function showSection(path: string, own?: AnyRouter): void {
  const router = own ?? bound;
  if (!router) return;
  const pane = activeKey();
  // The same page with the same pane would be an entry Back seems to ignore.
  if (pane === entryPane(router) && alreadyShown(router, path)) return;
  void router.navigate({ to: path, ...(pane && { state: { pane } }) });
}

/** Shows the list of a section. The body stays. `own` serves a frame whose router `buildRouter` did not make. */
export function goSection(path: string, own?: AnyRouter): void {
  // The body stays, so a folded list would hide the whole answer to the press.
  useLayout.getState().showList();
  showSection(path, own);
}

/** A change the user made to what is in front: another tab makes an entry, another pane of the tab does not. */
function follow(router: AnyRouter, before: Layout, now: Layout): void {
  const a = activePane(before);
  const b = activePane(now);
  if (!a || !b) return;
  const from = targetKey(a);
  const to = targetKey(b);
  if (from === to) return;
  const left = findPane(before, from)!.tab.id;
  const entered = findPane(now, to)!.tab.id;
  // Nothing for a pane that closed or moved to another tab, nor for one that came from another tab.
  if (findPane(now, from)?.tab.id !== left || findPane(before, to)?.tab.id !== entered) return;
  if (left === entered) memory.set(entryKey(router), to);
  else recordPane();
}

/** Every way to switch tabs and panes ends in the store, so the history follows the store. */
function watch(router: AnyRouter): () => void {
  let settled = useWorkbench.getState().layout;
  return useWorkbench.subscribe(({ layout }) => {
    // While the user goes through the recent tabs, the one in front is not the first of `recent` yet.
    if (layout === settled || layout.active !== layout.recent[0]) return;
    const before = settled;
    settled = layout;
    if (!quiet && bound === router) follow(router, before, layout);
  });
}

/** Back and forward: the pane of the entry, when it is still there. A closed one stays closed. */
function restore(router: AnyRouter): void {
  const pane = entryPane(router);
  if (!pane || !findPane(useWorkbench.getState().layout, pane)) return;
  quietly(() => changeLayout((layout) => focusPane(layout, pane)));
  requestFocus(pane);
}

/** Opens what the address names, then takes it out of the history: a reload or Back must not open it again. */
function openAddress(router: AnyRouter, pathname: string, search: Record<string, unknown>): void {
  const link = readLink(pathname, search);
  if (!link) return;
  quietly(() => applyLink(link));
  const { gateway, renderer } = search;
  // The address of a pane would read as a link again: the section that is shown takes its place.
  const section = sectionOf(pathname);
  const { publicHref } = router.buildLocation({
    to: section === "/search" || section === "/settings" ? listSection() : pathname,
    search: { ...(gateway !== undefined && { gateway }), ...(renderer !== undefined && { renderer }) },
  });
  const pane = activeKey();
  router.history.replace(publicHref, pane ? { pane } : {});
}

/** Ties the body to the addresses and the history of the main window's router. */
export function bindHistory(router: AnyRouter): () => void {
  bound = router;
  let started = false;
  const offs = [
    router.subscribe("onBeforeNavigate", ({ toLocation }) => {
      // StrictMode builds two routers; the one that loads is the one on the screen.
      bound = router;
      openAddress(router, toLocation.pathname, toLocation.search as Record<string, unknown>);
      // The entry the window starts on, or one of a plain navigation, names no pane: Back needs one.
      const pane = activeKey();
      // The first one keeps it in the entry itself: tabs are restored after a reload, the memory is not.
      // "/" only redirects.
      const first = !started && toLocation.pathname !== "/";
      if (first) started = true;
      if (!pane || entryPane(router)) return;
      if (first) router.history.replace(router.history.location.href, { ...router.history.location.state, pane });
      else memory.set(entryKey(router), pane);
    }),
    (router.history as RouterHistory).subscribe(({ action }) => {
      if (bound === router && (action.type === "BACK" || action.type === "FORWARD" || action.type === "GO"))
        restore(router);
    }),
    watch(router),
  ];
  return () => {
    for (const off of offs) off();
    if (bound === router) bound = undefined;
  };
}
