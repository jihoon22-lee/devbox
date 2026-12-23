import { mainWindow } from "../../shell/mainWindow";
import { scopeOf, useCurrentProject } from "../projects/store";
import { useTerminalFocus } from "./focus";
import { activeSession, carryTab, scopeKey, useTerminalLayout } from "./store";

/** Leaves the current scope for everything, taking the open tab and its focus along. */
export function showEverything(): void {
  const scope = scopeOf(useCurrentProject.getState());
  if (scope.kind === "all") return;
  // A popout holds only a copy of the layouts; writing it would undo the main window's.
  if (mainWindow()) {
    const from = scopeKey(scope);
    const layout = useTerminalLayout.getState().byProject[from];
    const tab = layout?.tabs.find((tab) => tab.id === layout.active);
    if (tab) {
      const focused = activeSession(from);
      useTerminalLayout.getState().update("all", (target) => carryTab(target, tab));
      if (focused) useTerminalFocus.getState().focus("all", focused);
    }
  }
  // Last: the page must find the tab under "all" when it first renders that scope, or it mounts anew.
  useCurrentProject.getState().set(undefined);
}
