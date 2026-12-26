import type { PermissionLock } from "../../../rpc/gen/rpc";
import { conversation } from "../test-fixtures";
import { toolText } from "./toolText";

type Locked = PermissionLock | null;
const chat = (tool: string, permissionLockedBy: Locked) => conversation("c", { tool, permissionLockedBy });
const COMMON = toolText("none");
const BASE = COMMON.permission(chat("none", null));

/** What is said of a permission that cannot be chosen, and of a tool that then runs without asking. */
test.each<[string, Locked, string, string | undefined]>([
  ["opencode", null, BASE, undefined],
  [
    "opencode",
    "folder",
    "이 폴더의 설정이 승인을 대신할 수 있어 권한을 고를 수 없습니다.",
    "이 폴더의 OpenCode 설정에 따라 묻지 않고 실행할 수 있습니다.",
  ],
  [
    "opencode",
    "command",
    // Also what holds it in `/etc/opencode` comes as `command`.
    "프로필의 명령이나 이 PC의 OpenCode 설정(/etc/opencode)이 무엇을 먼저 물을지 정할 수 있어 권한을 고를 수 없습니다. 설정의 도구 프로필과 /etc/opencode를 확인해 보세요.",
    "프로필의 명령이나 이 PC의 OpenCode 설정(/etc/opencode)에 따라 묻지 않고 실행할 수 있습니다.",
  ],
  ["antigravity", null, BASE, undefined],
  [
    "antigravity",
    "folder",
    "이 폴더의 훅이 승인을 대신할 수 있어 권한을 고를 수 없습니다.",
    "이 폴더의 훅에 따라 묻지 않고 실행할 수 있습니다.",
  ],
  [
    "antigravity",
    "command",
    "프로필의 명령에 적힌 대로 묻지 않고 실행합니다.",
    "프로필의 명령에 적힌 대로 묻지 않고 실행합니다.",
  ],
  // The words of a tool are not those of another one.
  ["codex", "folder", BASE, undefined],
  ["claude", "command", BASE, undefined],
])("%s, locked by %s", (tool, locked, permission, asConfigured) => {
  const text = toolText(tool);
  expect(text.permission(chat(tool, locked))).toBe(permission);
  expect(text.asConfigured(chat(tool, locked))).toBe(asConfigured);
});

test("an instruction that may have arrived cannot be looked for in their records", () => {
  const [opencode, antigravity] = [toolText("opencode"), toolText("antigravity")];
  expect([opencode.history, antigravity.history]).toEqual([false, false]);
  expect(opencode.resend).toBe("이미 대화에 들어갔을 수 있습니다. 다시 보내면 두 번 전해질 수 있습니다.");
  // It is not known of this one.
  expect(antigravity.resend).toBeUndefined();
});

test("the commands of OpenCode that only a terminal has are named", () => {
  expect(toolText("opencode").terminal).toBe("/init, /review, /goal, /automation은 터미널에서 쓸 수 있습니다.");
  expect(toolText("antigravity").terminal).toBe(COMMON.terminal);
});
