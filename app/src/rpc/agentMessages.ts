import type { PairProblem } from "./gen/rpc";
import {
  chatUnsupported,
  cloneMessage,
  field,
  files,
  firstInstructionCommand,
  folderInUse,
  folderUseUnknown,
  hooksFolderExists,
  type Message,
  type Messages,
  path,
  promptOption,
  shellQuote,
  toolMissing,
} from "./messageDetail";

export const submoduleDiscardMessage = {
  title: "하위 모듈의 저장소를 보호하기 위해 작업을 폐기할 수 없습니다.",
  action: "작업 폴더에서 하위 모듈 상태를 확인하고 변경 사항과 로컬 커밋을 백업하세요.",
};
export const submoduleUnknownDiscardMessage = {
  title: "하위 모듈 여부를 확인하지 못해 작업을 폐기할 수 없습니다.",
  action: "작업 폴더와 Git 상태를 확인한 뒤 다시 시도하세요.",
};
export const pairProblems: Record<PairProblem, string> = {
  wider: "이 대화보다 넓은 권한입니다",
  permission: "이 권한을 지금은 쓸 수 없습니다",
  shared: "이 대화도 이 폴더에서 작업합니다. 함께 바꿔도 되는지 확인하세요.",
  changed: "값이 바뀌었습니다. 다시 확인하세요.",
  settings: "폴더의 도구 설정 파일이 너무 크거나 읽을 수 없어 맡길 수 없습니다",
  profile: "도구 프로필이 바뀌었습니다",
  launcher: "도구의 실제 실행 파일을 확인할 수 없습니다. 도구를 직접 실행하는 프로필을 선택하세요.",
  askEveryTime: "열 때마다 확인해야 하는 도구 설정이 있어 자동으로 작업을 맡길 수 없습니다.",
  project: "프로젝트나 기준 브랜치를 쓸 수 없습니다",
};
type Domain = "agents" | "projects" | "terminal";
export const WORKTREE_DELETE_WARNING =
  "작업 폴더를 지우면 Git이 무시하는 파일도 함께 삭제됩니다. 필요한 파일은 미리 작업 폴더 밖에 보관하세요.";
/**
 * What a closed task's cleanup notice says to do (see `cleanupMessages.ts`). The code's own action
 * was written for the merge or PR that failed, and the closed task has nothing to retry. What
 * cleanup left is cleaned from the list in settings, which offers a work folder only while it is
 * clean and still at the head the task closed with, so a commit would take it out of the list for
 * good.
 */
export const CLEANUP_LIST = "설정 → 에이전트 → 정리 후보";
export const SAVE_WORKTREE_CHANGES = "필요한 변경을 작업 폴더 밖에 보관하세요.";
export const CLEANUP_ACTION = `${CLEANUP_LIST}에서 남은 항목을 확인하세요.`;
/** For a closed task's cleanup error that carries no code this table knows. */
export const CLEANUP_UNKNOWN: Message = { title: "원인을 확인하지 못했습니다.", action: CLEANUP_ACTION };
/**
 * `agents.teardown_failed`: the daemon names the command by its 1-based place in the list, never by
 * its text, and ran it in the work folder, so a command with relative paths acts the same there.
 * Without an exit code it was killed, or stopped at the daemon's limit (`COMMAND_TIMEOUT` in
 * crates/agents/src/action_cleanup.rs, pinned to this copy by a test there). Only closed tasks
 * can reappear in the cleanup list, once the work folder is clean at the original head.
 */
export function teardownFailed(detail: unknown, where: "notice" | "list" | "discard"): Message {
  const index = field(detail, "index");
  const code = field(detail, "exit_code");
  const command = `.devbox/devbox.toml의 [agent] teardown ${typeof index === "number" ? `${index}번째 ` : ""}명령`;
  const list = where === "list" ? "정리 후보" : CLEANUP_LIST;
  return {
    title:
      typeof code === "number"
        ? `정리 명령이 실패했습니다(종료 코드 ${code}).`
        : code === null
          ? "정리 명령이 60초 제한 시간을 넘겨 중단됐거나 강제로 종료됐습니다."
          : "정리 명령이 실패했습니다.",
    action:
      where === "discard"
        ? `${command}을 작업 폴더에서 직접 실행해 원인을 고친 뒤 다시 폐기하세요.`
        : `${SAVE_WORKTREE_CHANGES} 프로젝트 설정 파일 ${command}을 고치세요. 폴더를 작업 종료 시점의 상태로 맞춰야 ${list}에 다시 표시됩니다.`,
  };
}
/** Messages for agent tasks, projects and terminals. */
export const AGENT_MESSAGES: Messages<Domain> = {
  "terminal.command_too_long": {
    title: "터미널 명령이 너무 깁니다.",
    action: "명령을 UTF-8 기준 64KiB 이내로 줄여 주세요.",
  },
  "terminal.command_invalid": {
    title: "터미널 명령에 사용할 수 없는 문자가 있습니다.",
    action: "널 문자를 제거해 주세요.",
  },
  "terminal.invalid_cursor": { title: "터미널 목록 위치가 올바르지 않습니다.", action: "목록을 새로고침해 주세요." },
  "terminal.list_changed": { title: "조회 중 터미널 목록이 변경되었습니다.", action: "목록을 다시 조회해 주세요." },
  "terminal.title_too_long": { title: "터미널 제목이 너무 깁니다.", action: "제목을 256자 이내로 줄여 주세요." },
  "terminal.invalid_size": { title: "터미널 크기가 올바르지 않습니다.", action: "가로와 세로를 확인해 주세요." },
  "terminal.stream_unavailable": { title: "터미널 스트림을 열 수 없습니다.", action: "다시 연결해 주세요." },
  "terminal.not_found": { title: "터미널을 찾을 수 없습니다.", action: "목록을 새로 확인해 주세요." },
  "terminal.project_not_found": {
    title: "터미널의 프로젝트를 찾을 수 없습니다.",
    action: "프로젝트를 다시 선택해 주세요.",
  },
  "terminal.cwd_invalid": {
    title: "터미널 시작 폴더를 열 수 없습니다.",
    action: "WSL 안의 폴더 경로를 확인해 주세요.",
  },
  "terminal.agent_owned": {
    title: "에이전트가 소유한 터미널입니다.",
    action: "에이전트 화면에서 작업을 종료해 주세요.",
  },
  "terminal.launch_owned": { title: "시작 구성이 연 터미널은 프로젝트 연결을 바꿀 수 없습니다." },
  "terminal.origin_unconfirmed": {
    title: "연 방법을 알 수 없는 터미널입니다.",
    action: "터미널과 바꿀 프로젝트를 확인한 뒤 다시 시도해 주세요.",
  },
  "terminal.state_changed": {
    title: "그사이 터미널의 프로젝트 연결이 바뀌었습니다.",
    action: "지금 연결을 확인하고 다시 골라 주세요.",
  },
  "agents.input_too_large": {
    title: "지시문이나 누적 이력이 너무 큽니다.",
    action: "지시를 줄이거나 새 작업에서 계속하세요.",
  },
  "agents.pr_title_too_long": {
    title: "PR 제목이 너무 깁니다.",
    action: "제목을 UTF-8 기준 64KiB 이내로 줄여 주세요.",
  },
  "agents.squash_message_too_long": {
    title: "병합 커밋 메시지가 너무 깁니다.",
    action: "메시지를 UTF-8 기준 64KiB 이내로 줄여 주세요.",
  },
  "agents.teardown_command_too_long": {
    title: "정리 명령이 너무 깁니다.",
    action: "명령을 UTF-8 기준 64KiB 이내로 줄여 주세요.",
  },
  "agents.teardown_command_invalid": {
    title: "정리 명령에 사용할 수 없는 문자가 있습니다.",
    action: "널 문자를 제거해 주세요.",
  },
  // A closed task's cleanup, by default; the cleanup list and a discard say their own next step.
  "agents.teardown_failed": (d) => teardownFailed(d, "notice"),
  // Git removes such a folder only with force, which devbox never uses, and the force takes the
  // submodules' uncommitted changes and unpushed commits with it, so the copy says to commit and
  // push first. The command names the folder from the detail and runs in the project folder: run
  // outside any checkout, Git does not find the folder. Deleting the folder by hand instead would
  // leave it registered, and its branch would never be listed again.
  "agents.worktree_has_submodules": (d) => ({
    title: "하위 모듈이 있는 작업 폴더는 devbox가 지우지 않습니다.",
    action: `${WORKTREE_DELETE_WARNING} 하위 모듈의 변경은 커밋하고 커밋은 push한 뒤 프로젝트 폴더의 터미널에서 git worktree remove --force ${path(d) ? shellQuote(path(d)) : "<폴더>"}로 직접 지우세요.`,
  }),
  // For a discard. A closed task's cleanup says its own next step (`cleanupMessages.ts`).
  "agents.folder_in_use": (d) => folderInUse(d, "다시 시도하세요."),
  "agents.folder_use_unknown": folderUseUnknown("다시 시도하세요."),
  "agents.delivery_unknown": {
    title: "지시 전달 결과를 확인할 수 없습니다.",
    action: "터미널을 확인한 뒤 새 지시를 보내세요. 자동으로 다시 보내지 않습니다.",
  },
  "agents.awaiting_input": {
    title: "에이전트가 선택을 기다리고 있습니다.",
    action: "터미널에서 승인이나 선택을 마친 뒤 다시 보내세요.",
  },
  "agents.tool_starting": {
    title: "에이전트가 시작하는 중입니다.",
    action: "터미널에 에이전트 화면이 나타나면 다시 보내세요.",
  },
  "agents.control_characters": {
    title: "보낼 글에 제어 문자가 있어 보내지 않았습니다.",
    action:
      "제어 문자는 터미널에서 키 입력으로 처리됩니다. 탭·줄바꿈 말고 다른 제어 문자(터미널 출력의 색 코드 등)를 지운 뒤 다시 보내세요.",
  },
  "agents.claude_conversation_unavailable": {
    title: "이 작업에서 재개할 Claude Code 대화 기록을 찾지 못했습니다.",
    action: "[새 대화로 시작]이나 [목록에서 정리]를 선택하세요.",
  },
  "agents.resume_unavailable": {
    title: "에이전트를 이어서 실행할 수 없습니다.",
    action: "이전 도구 실행을 확인할 수 없습니다. 새 작업을 만들어 주세요.",
  },
  "agents.tool_running": {
    title: "도구가 아직 실행 중입니다.",
    action: "도구가 끝난 뒤 [재개]를 다시 누르세요. 도구까지 끝내려면 확인 창에서 [세션 끝내기]를 누르세요.",
  },
  "agents.close_unavailable": {
    title: "지금은 이 확인으로 세션을 끝낼 수 없습니다.",
    action: "[취소]를 누르고 작업 폴더 상태를 다시 확인해 주세요.",
  },
  "agents.review_unavailable": {
    title: "고정된 검토 객체를 찾을 수 없습니다.",
    action: "저장된 작업과 커밋 기록은 유지됩니다. Git 객체 보관 상태를 확인해 주세요.",
  },
  "agents.discard_snapshot_unavailable": (d) =>
    field(d, "reason") === "submodule_safety"
      ? submoduleDiscardMessage
      : field(d, "reason") === "submodule_check_failed"
        ? submoduleUnknownDiscardMessage
        : {
            title: "삭제할 파일의 상태를 확인하지 못했습니다.",
            action: "파일을 읽을 수 있는지와 크기를 확인한 뒤 다시 검토하세요.",
          },
  "agents.chat_unreadable": {
    title: "저장된 대화를 읽을 수 없습니다",
    action: "Devbox를 최신 버전으로 업데이트해 주세요.",
  },
  "agents.chat_task": { title: "대화로 실행하는 작업입니다", action: "[대화]에서 이어 가세요." },
  "agents.delegation_unavailable": (d) => ({
    title: `${field(d, "tool") ?? "이 도구"}에서는 작업 위임을 쓸 수 없습니다.`,
  }),
  "agents.delegation_changed": { title: "다른 창에서 작업 위임 설정을 바꿨습니다. 바뀐 설정을 보고 다시 저장하세요." },
  "agents.delegation_empty": { title: "맡길 대상을 하나 이상 더하세요." },
  "agents.delegation_child": { title: "맡은 작업은 다시 작업을 맡길 수 없습니다." },
  "agents.delegation_step": { title: "작업 위임을 켜려면 이 대화의 권한을 먼저 선택하세요." },
  "agents.pair_invalid": (d) => {
    const why = field(d, "why");
    const reason =
      typeof why === "string" && Object.hasOwn(pairProblems, why)
        ? pairProblems[why as PairProblem]
        : pairProblems.changed;
    return { title: `‘${field(d, "name") ?? "맡길 대상"}’ — ${reason}` };
  },
  "agents.chat_changed": {
    title: "그 사이 대화가 다시 열렸습니다",
    action: "지금 내용을 확인하고 다시 보내세요.",
  },
  "agents.children_changed": {
    title: "함께 멈출 맡긴 작업이 바뀌었습니다",
    action: "지금 실행 중인 작업을 확인한 뒤 다시 누르세요.",
  },
  "agents.seats_full": {
    title: "함께 실행할 수 있는 맡긴 작업이 모두 실행 중입니다",
    action: "하나를 중단하거나 끝나기를 기다린 뒤 다시 하세요.",
  },
  "agents.folder_shared": (d) => ({
    title: `${field(field(d, "task"), "title") ?? "다른"} 작업이 같은 폴더에서 실행 중입니다`,
    action: "끝난 뒤 다시 하거나, 맡긴 대화의 [작업 위임]에서 이 대상이 폴더를 함께 바꿔도 된다고 확인하세요.",
  }),
  "agents.chat_off": { title: "도구가 종료된 상태입니다", action: "[재연결]한 뒤 다시 보내세요." },
  "agents.chat_open": { title: "이미 연결된 대화입니다", action: "그대로 이어서 보내세요." },
  "agents.old_process": {
    title: "이전에 실행한 도구가 남아 있어 바꿀 수 없습니다",
    action: "[재연결]하거나 작업을 끝내세요.",
  },
  "agents.move_refused": {
    title: "도구가 거절한 지시가 남아 있습니다",
    action: "먼저 [초안으로 되돌리기]를 누르세요.",
  },
  "agents.handover_blocked": {
    title: "이 프로필은 다른 폴더나 대화에서 시작할 수 있습니다",
    action: "다른 프로필을 고르세요.",
  },
  "agents.confirm_folder_settings": {
    title: "터미널에서 폴더의 도구 설정을 제외할 수 없습니다",
    action: "폴더의 도구 설정을 사용해도 되는지 확인하세요.",
  },
  "agents.turn_running": {
    title: "답변 중이라 보내지 않았습니다",
    action: "[전송 예약]을 누르거나 답변이 끝난 뒤 보내세요.",
  },
  "agents.turn_over": { title: "개입하려던 답변이 이미 끝났습니다", action: "[보내기]로 보내세요." },
  "agents.steer_unavailable": { title: "지금은 개입할 수 없습니다", action: "[전송 예약]을 누르세요." },
  "agents.instruction_reused": {
    title: "같은 요청으로 다른 지시를 보냈습니다",
    action: "지금 내용으로 보내려면 다시 누르세요.",
  },
  "agents.request_closed": {
    title: "이미 끝난 요청입니다",
    action: "대화에서 지금 상태를 확인하세요.",
  },
  "agents.request_changed": {
    title: "요청의 내용이 바뀌었습니다",
    action: "바뀐 내용을 확인하고 답하세요.",
  },
  "agents.answer_invalid": {
    title: "답을 보내지 못했습니다",
    action: "비었거나 맞지 않는 칸을 고치세요.",
  },
  "agents.instruction_changed": {
    title: "이미 바뀌었거나 보낸 지시입니다",
    action: "예약 목록을 확인하세요.",
  },
  "agents.text_may_be_command": {
    title: "/로 시작하는 글은 도구가 명령으로 실행할 수 있어 보내지 않았습니다",
    action: "앞에 설명을 붙여 보내세요.",
  },
  "agents.command_unknown": (d) => ({
    title: `이 도구에 없는 명령입니다: ${field(d, "name")}`,
    action: "명령 목록에서 다시 고르세요.",
  }),
  "agents.work_running": {
    title: "아직 실행 중인 작업이 있습니다",
    action: "무엇이 끝나는지 확인한 뒤 계속하세요.",
  },
  "agents.folder_trust": (d) =>
    files(d)
      ? { title: "이 폴더에 도구 설정 파일이 있습니다", action: "설정을 쓸지 고른 뒤 다시 시작하세요." }
      : {
          title: "이 폴더에서 이 도구를 쓸지 확인하지 않았습니다",
          action: "이 폴더에서 쓸지 고른 뒤 다시 시작하세요.",
        },
  "agents.setting_unknown": {
    title: "지금은 쓸 수 없는 값입니다",
    action: "목록에서 다시 고르세요. 고를 수 있는 권한은 폴더의 도구 설정과 프로필의 명령에 따라 달라집니다.",
  },
  "agents.settings_changed": {
    title: "그 사이 설정이 바뀌었습니다",
    action: "지금 값을 확인하고 다시 바꾸세요.",
  },
  "agents.setting_widens": { title: "권한이 넓어집니다", action: "달라지는 범위를 확인한 뒤 바꾸세요." },
  "agents.compact_unavailable": {
    title: "지금은 문맥을 압축할 수 없습니다",
    action: "답변과 요청이 끝난 뒤 다시 시도하세요.",
  },
  "agents.image_refused": (d) => {
    const reason = field(d, "reason");
    if (reason === "size") {
      return {
        title: "그림은 모두 합쳐 10 MiB까지 보낼 수 있습니다",
        action: "크기를 줄이거나 몇 개를 빼세요.",
      };
    }
    if (reason === "count") {
      return { title: "한 지시에 그림을 8개까지 넣을 수 있습니다", action: "몇 개를 빼세요." };
    }
    if (reason === "hash") return { title: "올리는 동안 그림이 바뀌었습니다", action: "다시 넣으세요." };
    return {
      title: "PNG, JPEG, GIF, WebP 그림만 보낼 수 있습니다",
      action: "다른 형식으로 바꿔 다시 넣으세요.",
    };
  },
  // Not shown: the app sends the rest from where the daemon is.
  "agents.image_offset": { title: "그림을 다 올리지 못했습니다", action: "다시 시도하세요." },
  "agents.image_missing": { title: "그림을 찾을 수 없습니다", action: "그림을 빼거나 다시 넣으세요." },
  "agents.images_unsupported": {
    title: "이 도구는 그림을 받지 않습니다",
    action: "그림을 빼고 보내세요.",
  },
  "agents.preset_name_taken": { title: "같은 이름의 시작 프로필이 있습니다", action: "다른 이름을 쓰세요." },
  "agents.preset_changed": { title: "다른 창에서 이 시작 프로필을 바꿨습니다", action: "다시 열어 확인하세요." },
  "agents.pin_limit": {
    title: "관심 대상은 32개까지 고정할 수 있습니다.",
    action: "더 이상 보지 않는 대상의 고정을 해제하세요.",
  },
  "agents.preset_limit": {
    title: "시작 프로필은 50개까지 저장할 수 있습니다",
    action: "쓰지 않는 것을 지우세요.",
  },
  "agents.chat_unsupported": chatUnsupported,
  "agents.chat_settings_path": { title: "OpenCode 설정 경로를 확인할 수 없어 터미널에서만 시작할 수 있습니다." },
  "agents.chat_tool_changed": (d) => ({
    title: `${field(d, "original")} 작업의 프로필이 지금은 ${field(d, "current")} 도구를 쓰므로 프로필을 되돌리거나 새 작업을 시작하세요.`,
  }),
  "agents.not_chat": { title: "대화로 시작한 작업이 아닙니다", action: "터미널에서 이어 가세요." },
  "agents.not_in_project": { title: "프로젝트에서 시작한 작업이 아니라 이 동작을 쓸 수 없습니다." },
  "agents.no_base_branch": { title: "기준 브랜치가 없는 작업이라 이 동작을 쓸 수 없습니다." },
  "agents.secrets_locked": {
    title: "참고 자료에서 비밀 값을 확인하지 못했습니다.",
    action: "설정의 [비밀]에서 잠금을 풀고 다시 시도하세요.",
  },
  "agents.list_changed": { title: "목록을 읽는 동안 작업이 바뀌었습니다.", action: "목록을 다시 확인해 주세요." },
  "agents.project_trust_required": {
    title: "프로젝트 명령 실행 승인이 필요합니다.",
    action: "명령 내용을 다시 확인하고 승인한 뒤 실행해 주세요.",
  },
  "agents.tool_unavailable": {
    title: "에이전트 도구의 실행 파일을 확인하지 못했습니다.",
    action: "셸 환경과 실행 파일이 있는 폴더를 확인한 뒤 다시 시도해 주세요.",
  },
  "agents.tool_missing": toolMissing,
  "agents.hooks_folder_exists": hooksFolderExists,
  "agents.first_instruction_command": firstInstructionCommand,
  "agents.prompt_option": promptOption,
  "agents.copy_failed": (d) => {
    const p = field(d, "path");
    const reason = field(d, "reason");
    const target = typeof p === "string" && p.length > 0 ? `(${p})` : "";
    const detail =
      reason === "exists"
        ? `복사 대상${target}이 작업 폴더에 이미 있습니다.`
        : reason === "unsafe_path"
          ? `복사 경로${target}가 프로젝트 밖이거나 심볼릭 링크를 포함합니다.`
          : `설정된 파일${target}을 작업 폴더로 복사하지 못했습니다.`;
    return {
      title: `[agent] copy 실패: ${detail}`,
      action: ".devbox/devbox.toml의 [agent] copy 경로와 파일 권한을 확인한 뒤 다시 시작하세요.",
    };
  },
  "agents.pane_capture_unavailable": {
    title: "에이전트 터미널 상태를 확인하지 못해 지시를 보내지 않았습니다.",
    action: "터미널 연결과 tmux 세션 상태를 확인한 뒤 다시 보내세요.",
  },
  "agents.exit_command_blocked": (d) => {
    const cmd = field(d, "command");
    const label = typeof cmd === "string" && cmd.length > 0 ? `\`${cmd}\`` : "종료 명령";
    return {
      title: `opencode 세션을 종료할 수 있는 ${label}은 지시로 보내지 않습니다.`,
      action: "세션을 끝내려면 작업 화면의 종료·폐기 기능을 사용하고, 지시문이라면 앞뒤 문장을 붙여 보내세요.",
    };
  },
  "projects.trust_required": {
    title: "프로젝트 명령 실행 승인이 필요합니다.",
    action: "명령 내용을 다시 확인하고 승인한 뒤 실행해 주세요.",
  },
  "projects.trust_preview_stale": {
    title: "프로젝트 경로나 설정이 바뀌었습니다.",
    action: "최신 명령 내용을 확인하고 다시 승인해 주세요.",
  },
  "projects.trust_context_invalid": {
    title: "명령 실행 위치를 확인할 수 없습니다.",
    action: "프로젝트와 작업 폴더를 다시 선택해 주세요.",
  },
  "projects.in_use": {
    title: "프로젝트에 에이전트 작업, 터미널 또는 이 PC 실행 정의가 남아 있습니다.",
    action:
      "열린 에이전트 작업과 터미널을 끝내세요. 직접 연 터미널은 [프로젝트 연결 바꾸기…]로 연결만 풀어도 됩니다. 남은 작업 폴더, 브랜치와 이 PC 실행 정의도 정리한 뒤 다시 시도하세요.",
  },
  "agents.title_invalid": {
    title: "에이전트 작업 제목을 확인해 주세요.",
    action: "120자 이내의 제목을 입력해 주세요.",
  },
  "agents.title_changed": (d) => ({
    title: `그사이 제목이 바뀌었습니다: ${field(d, "title")}`,
    action: "그래도 고치려면 다시 저장하세요.",
  }),
  "agents.request_reused": (d) => ({
    title: `이 요청으로 이미 시작한 작업이 있습니다: ${field(d, "title")}`,
    action: "그 작업은 목록에서 여세요. 지금 내용으로 따로 시작하려면 내용을 고친 뒤 [시작]을 누르세요.",
  }),
  "agents.task_deleted": { title: "기록을 지운 작업입니다", action: "새 작업으로 시작하세요." },
  "agents.past_unavailable": { title: "이 대화는 이어서 할 수 없습니다", action: "새 작업으로 시작하세요." },
  "agents.conversation_held": { title: "이미 이어서 하고 있는 작업이 있습니다", action: "그 작업으로 가세요." },
  "agents.confirm_alone": {
    title: "다른 곳에서 이 대화를 닫았는지 확인해 주세요",
    action: "닫은 것을 확인하고 다시 이어서 하세요.",
  },
  "agents.import_refused": (d) => ({
    title: "이 대화를 가져올 수 없습니다",
    action:
      field(d, "reason") === "folderSettings"
        ? "이 도구로 대화를 열 때 폴더 설정을 확인한 뒤 다시 가져오세요. 믿는 설정만 허용하세요."
        : "대화와 폴더를 확인하고 다시 가져오세요.",
  }),
  "agents.folder_invalid": (d) => ({
    title: `폴더를 열 수 없습니다: ${field(d, "path")}`,
    action: "WSL 안에 있고 열 권한이 있는 폴더인지 확인해 주세요.",
  }),
  "agents.folder_private": (d) => ({
    title: `Devbox가 쓰는 폴더에서는 시작할 수 없습니다: ${field(d, "path")}`,
    action: "다른 폴더를 선택하세요.",
  }),
  "agents.slug_exhausted": {
    title: "같은 이름의 에이전트 작업이 너무 많습니다.",
    action: "다른 제목을 입력하거나 브랜치 이름을 직접 입력해 주세요.",
  },
  "agents.not_found": { title: "에이전트 작업을 찾을 수 없습니다.", action: "목록을 다시 확인해 주세요." },
  "agents.project_not_found": {
    title: "에이전트 작업의 프로젝트를 찾을 수 없습니다.",
    action: "프로젝트를 다시 선택해 주세요.",
  },
  "agents.profile_not_found": {
    title: "에이전트 도구를 찾을 수 없습니다.",
    action: "사용할 도구를 다시 선택해 주세요.",
  },
  "agents.bad_state": {
    title: "현재 상태에서는 실행할 수 없습니다.",
    action: "에이전트 작업 상태를 다시 확인해 주세요.",
  },
  "agents.worktree_changes_hidden": {
    title: "Git 설정 때문에 작업 폴더의 변경을 모두 확인할 수 없습니다.",
    action:
      "작업 폴더에서 git ls-files -v로 assume-unchanged 또는 skip-worktree 표시를 확인하세요. 필요한 파일을 보관하고 해당 표시를 해제한 뒤 다시 시도하세요.",
  },
  "agents.worktree_dirty": {
    title: "작업 폴더에 커밋하지 않은 변경이 있습니다.",
    action: "변경을 확인하고 커밋한 뒤 다시 시도해 주세요.",
  },
  "agents.base_dirty": (detail) => ({
    title: "기준 체크아웃에 커밋하지 않은 변경이 있어 병합하지 않았습니다.",
    action: `기준 폴더의 변경을 커밋하거나 치운 뒤 다시 시도해 주세요.${files(detail) ? ` 변경 파일: ${files(detail)}` : ""}`,
  }),
  "agents.base_not_checked_out": {
    title: "기준 브랜치가 열려 있지 않습니다.",
    action: "프로젝트 폴더에서 기준 브랜치를 선택해 주세요.",
  },
  "agents.conflict": (detail) => ({
    title: "변경 내용이 충돌해 작업을 멈췄습니다.",
    action: `충돌 파일을 확인하고 기준 반영으로 해결해 주세요.${files(detail) ? ` 충돌 파일: ${files(detail)}` : ""}`,
  }),
  "agents.unmerged_commits": {
    title: "아직 병합하지 않은 커밋이 있습니다.",
    action: "폐기할 변경 내용을 확인해 주세요.",
  },
  "agents.gh_missing": { title: "GitHub CLI를 찾을 수 없습니다.", action: "WSL에 gh를 설치하고 로그인해 주세요." },
  "agents.not_repo": { title: "Git 저장소가 아닙니다.", action: "프로젝트 폴더를 확인해 주세요." },
  "agents.state_changed": {
    title: "확인한 뒤 작업이 바뀌었습니다.",
    action: "바뀐 내용을 확인하고 다시 실행하세요.",
  },
  // For a rebase, merge or PR. Where a closed task's cleanup stopped, finishing the operation would
  // take the folder out of the cleanup list for good, so that copy is its own (`cleanupMessages.ts`).
  "agents.operation_in_progress": {
    title: "다른 Git 작업이 진행 중입니다.",
    action: "진행 중인 작업을 마친 뒤 다시 시도해 주세요.",
  },
  "agents.worktree_gone": {
    title: "지금 이 위치에 작업 폴더가 없습니다.",
    action: "다른 디스크에 있는 폴더라면 디스크 연결이 끊겼을 수 있습니다. 그 디스크를 먼저 연결하세요.",
  },
  "agents.unsafe_worktree": {
    title: "작업 폴더의 소유 상태를 확인할 수 없습니다.",
    action: "등록된 작업 폴더와 경로를 확인해 주세요.",
  },
  // The daemon also refuses a name whose work folder exists, so the title names both.
  "agents.branch_exists": (d) => {
    const branch = field(d, "branch");
    if (branch === "agent") {
      return {
        title: "이미 agent 브랜치가 있어 agent/ 아래에 작업 브랜치를 만들 수 없습니다.",
        action: "저장소에서 기존 agent 브랜치 이름을 변경한 뒤 다시 시작해 주세요.",
      };
    }
    return {
      title:
        typeof branch === "string" && branch
          ? `같은 이름의 브랜치나 작업 폴더가 이미 있습니다: ${branch}`
          : "같은 이름의 브랜치나 작업 폴더가 이미 있습니다.",
      action: "브랜치 이름을 바꿔 다시 시작해 주세요.",
    };
  },
  "agents.worktree_add_partial": {
    title: "작업 폴더 준비가 일부만 완료되었습니다.",
    action: "남아 있는 폴더와 브랜치를 확인해 주세요.",
  },
  "agents.invalid_input": {
    title: "에이전트 작업의 입력값이 올바르지 않습니다.",
    action: "입력한 값을 확인해 주세요.",
  },
  "agents.session_missing": { title: "에이전트 실행이 끊겼습니다.", action: "에이전트 작업을 재개해 주세요." },
  "agents.session_metadata": (d) =>
    field(d, "diagnostic") === "unavailable"
      ? {
          title: "에이전트의 대화 기록을 읽지 못했습니다.",
          action:
            "잠시 뒤 [재개]를 다시 눌러 주세요. 계속 실패하면 작업 폴더와 파일은 그대로 있으니 [같은 지시로 새 작업]으로 다시 시작하세요.",
        }
      : {
          title: "에이전트의 대화 기록을 확인하지 못했습니다.",
          action:
            "Codex 대화 기록을 찾지 못해 이 작업은 재개할 수 없습니다. 작업 폴더와 파일은 그대로 있으니 [같은 지시로 새 작업]으로 다시 시작하세요.",
        },
  "projects.path_invalid": (d) => ({
    title: `경로를 열 수 없습니다: ${path(d)}`,
    action: "WSL 안의 절대 경로(/home/...)를 입력해 주세요.",
  }),
  "projects.not_directory": (d) => ({ title: `폴더가 아닙니다: ${path(d)}` }),
  "projects.already_exists": (d) => ({ title: `이미 등록한 프로젝트입니다: ${path(d)}` }),
  "projects.not_found": { title: "프로젝트를 찾을 수 없습니다.", action: "목록을 다시 확인해 주세요." },
  "projects.invalid_activity_aliases": {
    title: "활동 기록 별칭을 확인해 주세요.",
    action: "글자나 숫자를 포함해 64자 이내로, 서로 다른 별칭을 8개까지 입력하세요. 경로 구분자는 쓸 수 없습니다.",
  },
  "projects.activity_aliases_changed": {
    title: "다른 곳에서 이 프로젝트의 별칭을 바꿨습니다.",
    action: "현재 별칭을 확인한 뒤 다시 저장해 주세요.",
  },
  "projects.configuration_invalid": {
    title: "프로젝트 설정을 읽을 수 없습니다.",
    action: ".devbox/devbox.toml의 내용을 확인해 주세요.",
  },
  "projects.launch_profile_not_found": {
    title: "시작 구성의 에이전트 도구를 찾을 수 없습니다.",
    action: "프로젝트 시작 구성과 도구 프로필을 확인해 주세요.",
  },
  "projects.launch_tool_missing": toolMissing,
  "projects.launch_failed": {
    title: "시작 구성을 일부 실행하지 못했습니다.",
    action: "이미 시작한 터미널·에이전트·서비스를 확인한 뒤 다시 시도해 주세요.",
  },
  "projects.clone_invalid_url": { title: "저장소 주소가 올바르지 않습니다." },
  "projects.clone_target_exists": (d) => ({ title: `복제 대상 폴더가 이미 있습니다: ${path(d)}` }),
  "projects.clone_failed": (d) => ({
    title: "저장소를 복제하지 못했습니다.",
    action: `저장소 주소와 접근 권한, 대상 폴더를 확인해 주세요. 남아 있는 파일은 보존했습니다.${cloneMessage(d)}`,
  }),
  "projects.unsafe_prompt_path": { title: "지시문 템플릿 경로를 안전하게 읽을 수 없습니다." },
  "projects.prompt_limit_exceeded": {
    title: "지시문 템플릿이 허용 크기를 넘었습니다.",
    action: "파일은 50개 이내, 각 파일은 64 KiB 이내로 줄여 주세요.",
  },
  "projects.prompt_invalid_encoding": { title: "지시문 템플릿은 UTF-8 형식이어야 합니다." },
};
