// The requests that notices lead to, until the conversation has gone there. In this window's memory only.
import { create } from "zustand";
import { findPane } from "../../../workbench/layout";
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
const set = (task: string, requested?: Requested) =>
  useStore.setState(({ byTask }) => ({ byTask: { ...byTask, [task]: requested } }));

/**
 * The notice of a task was pressed, and the task opened. To be called at once after that: a screen that
 * is drawn in between gives its composer the focus.
 */
export function askForRequest(task: string): void {
  const notice = useNotifications.getState().items.find((item) => item.key === `agent:${task}`);
  // Refused by a limit, the task has no tab: a later look at it by hand is no way to this request.
  const open = findPane(useWorkbench.getState().layout, targetKey({ kind: "agent", id: task }));
  set(task, open && notice?.request !== undefined ? { position: notice.request, version: ++version } : undefined);
}

export const useRequested = (task: string): Requested | undefined => useStore(({ byTask }) => byTask[task]);

/** The conversation has gone there. One that was asked for since stays. */
export function requestHandled(task: string, version: number): void {
  if (useStore.getState().byTask[task]?.version === version) set(task);
}
