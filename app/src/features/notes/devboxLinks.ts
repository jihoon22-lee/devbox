import { type RpcClient, RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useToasts } from "../../ui";
import { startedHere } from "../../workbench/input";
import type { Target } from "../../workbench/target";
import { linkLabel } from "./subPage";

/** A link of a note to something of Devbox: `devbox:task/…`, `devbox:run/…`, `devbox:project/…`. */
export interface DevboxLink {
  kind: "task" | "run" | "project";
  id: string;
}

/** The daemon's `is_devbox_link`. */
export function readDevboxLink(href: string): DevboxLink | null {
  const [, kind, id] = /^devbox:(task|run|project)\/([a-z0-9]{1,64})$/.exec(href) ?? [];
  return kind && id ? { kind: kind as DevboxLink["kind"], id } : null;
}

export const devboxHref = ({ kind, id }: DevboxLink): string => `devbox:${kind}/${id}`;

/** The daemon's `devbox_link`. */
export const devboxLinkText = (link: DevboxLink, label: string) => `[${linkLabel(label)}](${devboxHref(link)})`;

const MISSING: Record<DevboxLink["kind"], string> = {
  task: "에이전트 작업을 찾을 수 없습니다.",
  run: "실행 기록을 찾을 수 없습니다.",
  project: "프로젝트를 찾을 수 없습니다.",
};
const GONE = new Set<string>(["agents.not_found", "runtime.run_not_found"]);

async function find(client: RpcClient, { kind, id }: DevboxLink): Promise<Target | undefined> {
  if (kind === "project") {
    const { items } = await client.call("projects.list", {});
    return items.some((project) => project.id === id) ? { kind: "source", projectId: id } : undefined;
  }
  try {
    if (kind === "task") await client.call("agents.get", { id });
    else await client.call("runtime.get", { runId: id });
  } catch (error) {
    if (error instanceof RpcError && GONE.has(error.code)) return undefined;
    throw error;
  }
  return { kind: kind === "task" ? "agent" : "run", id };
}

/**
 * Asks whether what the link names is there, and opens it; behind when the user went on meanwhile. When
 * it is gone that is said and nothing changes. `current` answers false when the link's note left its place.
 */
export async function openDevboxLink(
  client: RpcClient,
  link: DevboxLink,
  open: (target: Target, show?: "behind") => void,
  current: () => boolean = () => true,
): Promise<void> {
  const stayed = startedHere();
  const warn = (title: string) => useToasts.getState().push({ tone: "warn", title });
  try {
    const target = await find(client, link);
    if (!current()) return;
    if (!target) warn(MISSING[link.kind]);
    else if (stayed()) open(target);
    else open(target, "behind");
  } catch (failure) {
    if (!current()) return;
    const e = failure instanceof RpcError ? failure : new RpcError("internal");
    warn(messageText(e.code, e.detail, e.diagnosticId));
  }
}
