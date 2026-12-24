// Temporary: which sections draw their list beside the one body. It goes away with the last move.
import type { Target } from "./target";

export const MOVED: ReadonlySet<string> = new Set<string>([
  "/runs",
  "/notes",
  "/source",
  "/terminal",
  "/tools",
  "/agents",
]);

const PAGE_HOMES = {
  "agents-grid": "/agents",
  system: "/runs",
  tools: "/tools",
  search: "/search",
  settings: "/settings",
} as const;

/** The section of a target's kind: where the body is while other sections have none. */
export function homeOf(target: Target): string {
  switch (target.kind) {
    case "terminal":
      return "/terminal";
    case "document":
      return target.root === "vault" ? "/notes" : "/source";
    case "run":
    case "container":
      return "/runs";
    case "folder":
      return "session" in target ? "/terminal" : "/agents";
    case "source":
      return "/source";
    case "page":
      return PAGE_HOMES[target.name];
    default:
      return "/agents";
  }
}
