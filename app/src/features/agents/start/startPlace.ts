import { type RpcClient, RpcError } from "../../../rpc/client";
import type { Methods } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import type { StartSource } from "../../../shell/startSource";
import type { Scope } from "../../projects/store";
import type { AgentTask } from "../model";
import type { StartDraft } from "./startDraft";

type Place = Pick<StartDraft, "kind" | "path" | "projectId">;

/** Whether a project's rules apply: it is then required, trusted and remembered per tool. */
export const inProject = (kind: StartDraft["kind"]) => kind === "project" || kind === "worktree";

/** The project a new task is first linked to. */
const linkOf = (scope: Scope) => (scope.kind === "project" ? scope.id : null);

/** The place of a shell whose folder is not known, yet or at all. */
export const unknownFolder = (scope: Scope) => ({ kind: "directory" as const, path: "", projectId: linkOf(scope) });

/** The first place when there is no shell to ask. */
export function placeWithoutShell(source: Exclude<StartSource, { kind: "terminal" }> | null, scope: Scope): Place {
  const projectId = linkOf(scope);
  if (source) return { kind: "directory", path: source.path, projectId };
  return { kind: projectId ? "worktree" : "managed", path: "", projectId };
}

/** Where a new task starts from the pane that was active. A shell is asked for its folder. */
export async function defaultPlace(
  client: RpcClient,
  source: StartSource | null | undefined,
  scope: Scope,
): Promise<Place & { problem?: string }> {
  if (source?.kind !== "terminal") return placeWithoutShell(source ?? null, scope);
  const unknown = (reason: string) => ({
    ...unknownFolder(scope),
    problem: `${reason} 다른 위치를 고르거나 [폴더 바꾸기]로 폴더를 정해 주세요.`,
  });
  try {
    const { path } = await client.call("terminal.current_directory", { id: source.id });
    if (path.startsWith("/")) return placeWithoutShell({ kind: "folder", path }, scope);
    return unknown("셸의 폴더를 확인하지 못했습니다.");
  } catch (error) {
    const failure = error instanceof RpcError ? error : new RpcError("internal");
    return unknown(messageFor(failure.code, failure.detail).title);
  }
}

export function startTarget(draft: StartDraft): Methods["agents.start"]["params"]["target"] {
  if (draft.past) return { kind: "past", task: draft.past.task };
  const { kind, path, projectId } = draft;
  if (kind === "managed") return { kind, projectId };
  if (kind === "directory") return { kind, path, projectId };
  // [시작] is off until a project is chosen.
  if (kind === "project") return { kind, projectId: projectId! };
  return {
    kind,
    projectId: projectId!,
    baseBranch: draft.baseBranch.trim() || null,
    branch: draft.branch?.trim() || null,
  };
}

/** The open task whose work folder is `path` or holds it, compared name by name. */
export function workFolderTask(tasks: AgentTask[], path: string) {
  return tasks.find(
    (task) =>
      task.location === "worktree" &&
      task.state !== "closed" &&
      (path === task.workdir || path.startsWith(`${task.workdir}/`)),
  );
}
