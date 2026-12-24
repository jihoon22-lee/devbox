import type { Link } from "../../workbench/links";
import { sourceSearch, validCodeKey } from "./editor/location";
import { choosePanel } from "./gitTools";
import { useSource } from "./store";

/** A file opens in its project's Git tools, whatever the scope; without one the address is about the list. */
export function sourceLink({ root, path, line, column }: Record<string, unknown>): Link | undefined {
  // Checked here: an address the window starts on has not been through the route's parser.
  if (!validCodeKey({ root, path: path === undefined ? "_" : path })) return;
  const projectId = String(root).slice("project:".length);
  if (path === undefined) return { section: "/source", scope: { kind: "project", id: projectId } };
  const at = sourceSearch({ root, path, line, column });
  return {
    section: "/source",
    target: { kind: "source", projectId },
    prepare: () => {
      choosePanel(projectId, { panel: "editor" });
      void useSource
        .getState()
        .open({ root: at.root!, path: at.path! }, { pinned: true, location: { line: at.line, column: at.column } });
    },
  };
}
