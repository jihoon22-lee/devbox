/** Shared by the tests of shell panes: the list beside the body, as `/terminal` shows them. */

import { Area } from "../../workbench/Area";
import { openPane, targetsIn } from "../../workbench/layout";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { type Target, targetKey } from "../../workbench/target";
import { AgentDataProvider } from "../agents/AgentData";
import { useShellPanes } from "./shellPanes";
import { TerminalRoute } from "./TerminalRoute";

export function ShellScreen() {
  useShellPanes();
  return (
    <>
      <TerminalRoute />
      {/* The first screen lists the tasks. */}
      <AgentDataProvider>
        <Area />
      </AgentDataProvider>
    </>
  );
}

export const shell = (id: string): Target => ({ kind: "terminal", id });
export const shellKey = (id: string) => targetKey(shell(id));

/** Opens a tab for the shell, or splits the pane of `beside`. The last one opened is shown. */
export function openShell(id: string, place: "tab" | "right" | "down" = "tab", beside?: string): void {
  changeLayout((layout) =>
    openPane(layout, shell(id), { place, show: true, beside: beside === undefined ? undefined : shellKey(beside) }),
  );
}

/** The shells of each tab. */
export const openShells = () =>
  useWorkbench
    .getState()
    .layout.tabs.map((tab) => targetsIn(tab.root).map((target) => (target.kind === "terminal" ? target.id : "")));
