/** What `/tools` draws: the list beside the one body. */
import { findPane } from "../../workbench/layout";
import { useWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { rootOf, ToolsList } from "./ToolsList";
import { useToolsView } from "./toolsView";

export function ToolsRoute() {
  const projectId = useCurrentProject((state) => state.id) ?? undefined;
  const open = useWorkbench((state) => !!findPane(state.layout, "page:tools"));
  const { view = "api", tool, root } = useToolsView((state) => state.view);
  // A runner that is shown owns its root, not the request tab behind it.
  const runnerRoot = open && view === "api" && tool === "runner" ? rootOf(root) : undefined;
  return <ToolsList projectId={projectId} environmentRoot={runnerRoot} />;
}
