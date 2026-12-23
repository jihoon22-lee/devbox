import { useId } from "react";
import { WORKTREE_DELETE_WARNING } from "../../rpc/agentMessages";
import { cleanupMessage } from "../../rpc/cleanupMessages";
import type { CleanupOptions } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";

type Kind = "worktrees" | "branches";
/**
 * Next to an item the daemon lists in `offBase`: a task closed by squash or PR whose automatic
 * cleanup stopped. Its branch's individual commits are absent from the base branch.
 */
export const OFF_BASE = "스쿼시·PR로 닫힘 — 브랜치의 개별 커밋은 기준 브랜치에 없습니다";
/**
 * The daemon lists apart (`submodules`) a closed task's work folder that passes every check but
 * holds initialized submodules: Git removes it only with force, which devbox never uses. It is
 * shown with how to remove it, outside the selectable items.
 */
const KEPT = "직접 지울 작업 폴더";
/** Folders the daemon lists apart (`inUse`): something is inside, so they cannot be selected. */
const USED = "사용 중인 폴더";

/** The work folders and branches to pick, then the folders that cannot be picked and why. */
export function CleanupLists({
  data,
  selected,
  disabled,
  onToggle,
}: {
  data: CleanupOptions;
  selected: Record<Kind, string[]>;
  disabled: boolean;
  onToggle: (kind: Kind, value: string, checked: boolean) => void;
}) {
  const offBase = new Set(data.offBase);
  const noteId = useId();
  const warningId = data.worktrees.length ? `${noteId}-ignored` : undefined;
  return (
    <>
      {(["worktrees", "branches"] as const).map((kind) => (
        <fieldset key={kind} disabled={disabled} aria-describedby={kind === "worktrees" ? warningId : undefined}>
          <legend>{kind === "worktrees" ? "작업 폴더" : "브랜치"}</legend>
          {kind === "worktrees" && warningId && <p id={warningId}>{WORKTREE_DELETE_WARNING}</p>}
          {data[kind].map((value, index) => {
            const note = offBase.has(value) ? `${noteId}-${kind}-${index}` : undefined;
            return (
              <p key={value}>
                <label>
                  <input
                    type="checkbox"
                    aria-describedby={note}
                    checked={selected[kind].includes(value)}
                    onChange={(event) => onToggle(kind, value, event.target.checked)}
                  />{" "}
                  {value}
                </label>
                {note && <small id={note}> {OFF_BASE}</small>}
              </p>
            );
          })}
        </fieldset>
      ))}
      {!data.worktrees.length && !data.branches.length && <p>정리할 항목이 없습니다</p>}
      {!!data.inUse?.length && (
        <section aria-label={USED}>
          <h4>{USED}</h4>
          {data.inUse.map(({ path, users, total }) => {
            const message = cleanupMessage("agents.folder_in_use", { users, total }, "list");
            return (
              <p key={path}>
                {path}
                <small>
                  {" "}
                  {message.title} {message.action}
                </small>
              </p>
            );
          })}
        </section>
      )}
      {!!data.submodules?.length && (
        <section aria-label={KEPT}>
          <h4>{KEPT}</h4>
          {data.submodules.map((path) => {
            const message = messageFor("agents.worktree_has_submodules", { path });
            return (
              <p key={path}>
                {path}
                <small>
                  {" "}
                  {message.title} {message.action}
                </small>
              </p>
            );
          })}
        </section>
      )}
    </>
  );
}
