import { CLEANUP_ACTION, CLEANUP_LIST, SAVE_WORKTREE_CHANGES, teardownFailed } from "./agentMessages";
import type { ErrorCode } from "./client";
import { files, folderInUse, folderUseUnknown, type Message } from "./messageDetail";
import { messageFor } from "./messages";

// Cleanup cannot distinguish teardown output from concurrent edits. A new commit would
// also move the branch off the head needed to offer this folder in the cleanup list.
const CLEANUP_DIRTY = `Git이 무시하는 파일도 확인하고 ${SAVE_WORKTREE_CHANGES} 정리 명령이 파일을 남기면 명령을 수정하세요. 폴더를 작업 종료 시점의 상태로 맞춘 뒤`;

/**
 * `agents.operation_in_progress` where a closed task's cleanup stopped: the work folder holds a
 * merge, rebase, cherry-pick or revert that was started and not finished, whose state its removal
 * would take with it. Finishing it commits, which moves the folder off the head the task closed
 * with and takes it out of the cleanup list for good, so the copy says to abort it instead. It is
 * the folder's own operation, not another one, as the table's copy for a rebase or merge says. The
 * next step goes between `action` and `finished`.
 */
const CLEANUP_OPERATION = {
  title: "작업 폴더에 끝나지 않은 Git 작업(병합·cherry-pick 등)이 있습니다.",
  action: "작업 폴더에서 그 작업을 마치지 말고 중단한 뒤(예: git merge --abort, git cherry-pick --abort)",
  finished: "마치면 커밋이 생겨 이 작업 폴더는 다시 정리 후보에 나오지 않습니다.",
};

/**
 * What a closed task's cleanup that stopped says, in the task's notice or in the cleanup list's own
 * line. The notice is outside settings, so its next step names the whole way to the list; the
 * list's line says only to clean up again. In the notice the stored text, with any files it names,
 * is one [자세히] away, and the table's action, written for the operation that failed, gives way
 * to the list's. The list's line keeps the code's own message and names the files the error lists.
 */
export function cleanupMessage(code: ErrorCode, detail: unknown, where: "notice" | "list"): Message {
  const again = where === "notice" ? `${CLEANUP_LIST}에서 다시 정리하세요.` : "다시 정리하세요.";
  if (code === "agents.worktree_dirty") {
    const names = files(detail);
    const title = names
      ? "작업 폴더에 변경이 있어 폴더와 브랜치를 남겼습니다."
      : "작업 폴더가 그대로인지 확인할 수 없어 폴더와 브랜치를 남겼습니다.";
    const action = `${CLEANUP_DIRTY} ${again}`;
    return { title, action: where === "list" && names ? `${action} 변경 파일: ${names}` : action };
  }
  if (code === "agents.operation_in_progress") {
    const { title, action, finished } = CLEANUP_OPERATION;
    return { title, action: `${action} ${again} ${finished}` };
  }
  if (code === "agents.teardown_failed") return teardownFailed(detail, where);
  if (code === "agents.folder_in_use") return folderInUse(detail, again);
  if (code === "agents.folder_use_unknown") return folderUseUnknown(again);
  const message = messageFor(code, detail);
  if (where === "list") return message;
  // A folder devbox does not remove: the notice keeps how to remove it, then points to the list.
  if (code === "agents.worktree_has_submodules" || code === "agents.worktree_changes_hidden")
    return { ...message, action: `${message.action} ${CLEANUP_ACTION}` };
  return { title: message.title, action: CLEANUP_ACTION };
}
