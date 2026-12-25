import type { RunOwner } from "../../rpc/gen/rpc";

export type RunsSearch = {
  projectId?: string;
  /**
   * `personal`. Any other text stays here so that the link is refused, not read as another one. An empty
   * `owner` is dropped like the other empty values: the address then reads as if it had none.
   */
  owner?: string;
  runId?: string;
  task?: string;
};
export function runsSearch(search: Record<string, unknown>): RunsSearch {
  const result: RunsSearch = {};
  for (const key of ["projectId", "owner", "runId", "task"] as const) {
    if (typeof search[key] === "string" && search[key].trim()) result[key] = search[key];
  }
  return result;
}

/** What a notice and its address point at. The Windows app writes and reads the same (`core/notify.rs`). */
export type RunLink = ({ projectId: string } | { owner: "personal" }) & { runId?: string; task?: string };

const filled = (value: unknown): value is string => typeof value === "string" && !!value.trim();

/** Whose run an address names: one project, or personal, and never both. */
export function linkOwner({ projectId, owner }: Record<string, unknown>): RunOwner | undefined {
  if (owner === undefined) return filled(projectId) ? { kind: "project", id: projectId } : undefined;
  return owner === "personal" && projectId === undefined ? { kind: "personal" } : undefined;
}

/** `search` as a link, or nothing if any part of it is not one. */
export function runLink(search: Record<string, unknown>): RunLink | undefined {
  const { runId, task } = search;
  const owner = linkOwner(search);
  if (!owner || (runId !== undefined && !filled(runId)) || (task !== undefined && !filled(task))) return;
  return {
    ...(owner.kind === "project" ? { projectId: owner.id } : { owner: "personal" as const }),
    ...(runId !== undefined && { runId }),
    ...(task !== undefined && { task }),
  };
}
