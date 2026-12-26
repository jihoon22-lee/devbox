// The requests that notices lead to, until the conversation has gone there. In this window's memory only.
import { useSyncExternalStore } from "react";
import { create } from "zustand";
import { composing } from "../../../workbench/input";
import { findPane, type Layout } from "../../../workbench/layout";
import { interrupted } from "../../../workbench/open";
import { useWorkbench } from "../../../workbench/store";
import { targetKey } from "../../../workbench/target";
import { useNotifications } from "../../notifications/store";

interface Requested {
  /** The row of the request. */
  position: number;
  /** Another one each time it is asked for. */
  version: number;
}
const useStore = create<{ byTask: Record<string, Requested | undefined> }>(() => ({ byTask: {} }));
let version = 0;
let stop: (() => void) | undefined;

const waiting = () => Object.entries(useStore.getState().byTask).flatMap(([task, asked]) => (asked ? [task] : []));
function set(task: string, requested?: Requested) {
  useStore.setState(({ byTask }) => ({ byTask: { ...byTask, [task]: requested } }));
  if (waiting().length) stop ??= watch();
  else {
    stop?.();
    stop = undefined;
  }
}
const keyOf = (task: string) => targetKey({ kind: "agent", id: task });
const isOpen = (layout: Layout, task: string) => !!findPane(layout, keyOf(task));

const FIELDS = "input, textarea, select, [contenteditable]";
const SCROLLS = /^(Arrow(Up|Down)|Page(Up|Down)|Home|End| )$/;
/** Whether the user reads or writes on, there where it happened. */
function goesOn(event: Event, at: Element): boolean {
  switch (event.type) {
    case "compositionstart":
      return true;
    case "input":
      // Not the last word of a composition that the notice came into.
      return !composing();
    case "wheel":
      return !(event as WheelEvent).ctrlKey;
    case "keydown":
      return SCROLLS.test((event as KeyboardEvent).key) && !at.closest(FIELDS);
    default:
      // The list as well lets nothing else take it anywhere after a press in it.
      return !!at.closest('[role="log"]');
  }
}
const EVENTS = ["compositionstart", "input", "wheel", "keydown", "pointerdown"];

/** While something is asked for: it goes with its tab, and with a reader who went on without it. */
function watch(): () => void {
  const off = useWorkbench.subscribe(({ layout }, before) => {
    if (layout === before.layout) return;
    for (const task of waiting()) if (!isOpen(layout, task)) set(task);
  });
  const hear = (event: Event) => {
    const at = event.target;
    if (event.defaultPrevented || !(at instanceof Element)) return;
    const pane = at.closest("[data-pane-target]")?.getAttribute("data-pane-target");
    const task = waiting().find((each) => keyOf(each) === pane);
    if (task && goesOn(event, at)) set(task);
  };
  for (const type of EVENTS) window.addEventListener(type, hear, { capture: true, passive: true });
  return () => {
    off();
    for (const type of EVENTS) window.removeEventListener(type, hear, true);
  };
}

/**
 * The notice of a task was pressed, and the task opened. To be called at once after that: a screen that
 * is drawn in between gives its composer the focus.
 */
export function askForRequest(task: string, position?: number): void {
  const notice = useNotifications.getState().items.find((item) => item.key === `agent:${task}`);
  // Refused by a limit, the task has no tab: a later look at it by hand is no way to this request.
  const open = isOpen(useWorkbench.getState().layout, task);
  const row = position ?? notice?.request;
  set(task, open && row !== undefined ? { position: row, version: ++version } : undefined);
}

export const useRequested = (task: string): Requested | undefined => useStore(({ byTask }) => byTask[task]);

const LOOK_MS = 100;
/** Nothing tells that the last dialog, menu or composition is over. */
function look(changed: () => void) {
  const timer = setInterval(changed, LOOK_MS);
  return () => clearInterval(timer);
}
const unwatched = () => () => {};
/** The same once nothing is in front any more: until then nothing is moved under it, and nothing said. */
export function useDueRequest(task: string): Requested | undefined {
  const requested = useRequested(task);
  const behind = useSyncExternalStore(requested ? look : unwatched, () => !!requested && interrupted());
  return behind ? undefined : requested;
}

/** The conversation has gone there. One that was asked for since stays. */
export function requestHandled(task: string, version: number): void {
  if (useStore.getState().byTask[task]?.version === version) set(task);
}
