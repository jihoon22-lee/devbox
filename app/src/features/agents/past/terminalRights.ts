import type { ChatConversation } from "../../../rpc/gen/rpc";
import { AS_SET } from "../chat/settingView";
import { shown } from "../chat/unseen";

// The order of each adapter's choices without folder settings or profile overrides.
const commands = new Map([
  [
    "codex",
    new Map([
      ["read-only", "읽기만"],
      ["workspace", "폴더 안에서 쓰기"],
      ["full", "모두 허용"],
    ]),
  ],
  [
    "claude",
    new Map([
      ["plan", "계획만"],
      ["default", "실행 전에 묻기"],
      ["acceptEdits", "파일 수정 허용"],
      ["bypassPermissions", "모두 허용"],
    ]),
  ],
  [
    "omp",
    new Map([
      ["always-ask", "실행 전에 묻기"],
      ["write", "명령만 묻기"],
      ["yolo", "묻지 않고 실행"],
    ]),
  ],
]);
// A profile can lock the choices after one of them was used.
const labels = new Map(commands);
labels.set("opencode", new Map([["ask", "실행 전에 묻기"]]));
labels.set(
  "antigravity",
  new Map([
    ["plan", "계획 먼저"],
    ["default", "실행 전에 묻기"],
    ["accept-edits", "폴더 안 수정은 묻지 않기"],
  ]),
);
export function permissionName(chat: ChatConversation, value?: string) {
  return value === undefined
    ? AS_SET
    : shown(chat.permissions.find((p) => p.value === value)?.label ?? labels.get(chat.tool)?.get(value) ?? value);
}

/** As in chat/to_terminal.rs, a pending increase cannot establish a permission. */
function commandRight(chat: ChatConversation) {
  const carried = chat.carried?.permission;
  const chosen = chat.chosen.permission ?? carried;
  const confirmed = chat.reported.permission?.value ?? carried;
  const choices = Array.from(commands.get(chat.tool)?.keys() ?? []);
  if (
    !confirmed ||
    !chosen ||
    (!choices.includes(confirmed) && !(chat.tool === "omp" && confirmed === "always-ask-cached"))
  )
    return;
  return choices.includes(chosen) && choices.indexOf(chosen) < choices.indexOf(confirmed) ? chosen : confirmed;
}
export function terminalRights(chat: ChatConversation) {
  const selected = permissionName(chat, chat.chosen.permission);
  const level = commandRight(chat);
  const command = level
    ? `터미널 시작 명령에 넣을 권한은 ${permissionName(chat, level)}입니다.`
    : "터미널 시작 명령에는 권한을 따로 넣지 않습니다.";
  const current = chat.reported.permission;
  const kept =
    chat.tool === "codex"
      ? ` Codex에는 대화의 권한이 남습니다. 현재 권한은 ${current && !current.value ? shown(current.detail) : permissionName(chat, current?.value ?? chat.carried?.permission)}입니다.`
      : "";
  return `대화에서 고른 권한은 ${selected}입니다. ${command}${kept}`;
}
