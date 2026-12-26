import type { ChatConversation, TerminalPlan } from "../../../rpc/gen/rpc";
import { AS_SET } from "../chat/settingView";
import { shown } from "../chat/unseen";

// Labels only. Only the daemon decides what a terminal command carries.
const labels = new Map([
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

export function terminalRights(chat: ChatConversation, plan: TerminalPlan) {
  const selected = permissionName(chat, plan.chosenPermission);
  const command = plan.carriedPermission
    ? `터미널 시작 명령에 넣을 권한은 ${permissionName(chat, plan.carriedPermission)}입니다.`
    : plan.uncarriedPermission
      ? `${permissionName(chat, plan.uncarriedPermission)} 권한을 터미널에 넘길 수 없습니다.`
      : "터미널 시작 명령에는 권한을 따로 넣지 않습니다.";
  const current = plan.currentDetail ? shown(plan.currentDetail) : permissionName(chat, plan.currentPermission);
  const kept = chat.tool === "codex" ? ` Codex에는 대화의 권한이 남습니다. 현재 권한은 ${current}입니다.` : "";
  return `대화에서 고른 권한은 ${selected}입니다. ${command}${kept}`;
}
