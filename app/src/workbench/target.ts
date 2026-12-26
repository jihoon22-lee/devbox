import { keyId } from "../features/documents/offlineJournal";
import { validCodeKey } from "../features/source/editor/location";
import type { DocKey } from "../rpc/gen/rpc";

const PAGES = ["agents-grid", "agents-history", "system", "tools", "search", "settings"] as const;
export type PageName = (typeof PAGES)[number];

export type Target =
  | { kind: "terminal"; id: string }
  | { kind: "agent"; id: string }
  | { kind: "document"; root: string; path: string }
  | { kind: "run"; id: string }
  | { kind: "container"; id: string }
  | { kind: "folder"; task: string }
  | { kind: "folder"; session: string }
  | { kind: "source"; projectId: string }
  | { kind: "page"; name: PageName }
  /** A pane that waits for the user to choose what it shows. */
  | { kind: "empty"; id: string }
  /** Saved by a newer version: `raw` is written back as it was. */
  | { kind: "unknown"; raw: Record<string, unknown> };
export type TargetOf<K extends Target["kind"]> = Extract<Target, { kind: K }>;

/** The same target gives the same text, which starts with its kind. */
export function targetKey(target: Target): string {
  switch (target.kind) {
    case "document":
      return `document:${keyId(target)}`;
    case "folder":
      return "task" in target ? `folder:task:${target.task}` : `folder:session:${target.session}`;
    case "source":
      return `source:${target.projectId}`;
    case "page":
      return `page:${target.name}`;
    case "unknown":
      return `unknown:${JSON.stringify(target.raw)}`;
    default:
      return `${target.kind}:${target.id}`;
  }
}

/** The shell a pane is about: its own, or the one whose folder it shows. */
export function shellOf(target: Target): string | undefined {
  if (target.kind === "terminal") return target.id;
  return target.kind === "folder" && "session" in target ? target.session : undefined;
}

export const record = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);
export const validId = (value: unknown): value is string =>
  typeof value === "string" && !!value.trim() && value.length <= 256;

/** Notes follow the same rules for path parts as project files, and are Markdown. */
function validDocument(root: unknown, path: unknown): boolean {
  if (root !== "vault") return validCodeKey({ root, path });
  return validCodeKey({ root: "project:_", path }) && /\.md$/i.test(String(path));
}

/** `undefined` for a wrong shape; a kind this version does not know is kept as `unknown`. */
export function parseTarget(value: unknown): Target | undefined {
  if (!record(value) || typeof value.kind !== "string" || !value.kind) return;
  const { kind, id, root, path, task, session, projectId, name } = value;
  switch (kind) {
    case "terminal":
    case "agent":
    case "run":
    case "container":
    case "empty":
      return validId(id) ? { kind, id } : undefined;
    case "document":
      return validDocument(root, path) ? { kind, root: root as string, path: path as string } : undefined;
    case "folder":
      if (session === undefined) return validId(task) ? { kind, task } : undefined;
      return task === undefined && validId(session) ? { kind, session } : undefined;
    case "source":
      return validId(projectId) ? { kind, projectId } : undefined;
    case "page": {
      const page = PAGES.find((known) => known === name);
      return page ? { kind, name: page } : undefined;
    }
    default:
      return { kind: "unknown", raw: value };
  }
}

export function documentTarget(key: DocKey): TargetOf<"document"> {
  return { kind: "document", root: key.root, path: key.path };
}
