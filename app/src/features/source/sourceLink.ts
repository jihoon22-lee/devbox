import type { Link } from "../../workbench/links";
import { documentTarget } from "../../workbench/target";
import { sourceSearch, validCodeKey } from "./editor/location";
import { prepareOpen } from "./openFile";

/** A file opens in a pane of its own, whatever the scope; without one the address is about the list. */
export function sourceLink({ root, path, line, column }: Record<string, unknown>): Link | undefined {
  // Checked here: an address the window starts on has not been through the route's parser.
  if (!validCodeKey({ root, path: path === undefined ? "_" : path })) return;
  const projectId = String(root).slice("project:".length);
  if (path === undefined) return { section: "/source", scope: { kind: "project", id: projectId } };
  const at = sourceSearch({ root, path, line, column });
  const file = { root: at.root!, path: at.path! };
  return {
    section: "/source",
    target: documentTarget(file),
    // `applyLink` opens the target itself, after its own checks of an address from outside.
    prepare: () => prepareOpen(file, { line: at.line, column: at.column })(),
  };
}
