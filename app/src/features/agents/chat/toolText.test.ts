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

/** Pi and omp open with a permission, so it is what the tool reports that says whether it asks. */
test.each<[string, string | null | undefined, string | undefined]>([
  ["pi", "unasked", "Pi에는 실행 전에 묻는 방식이 없습니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다."],
  // Also before it has said anything.
  ["pi", undefined, "Pi에는 실행 전에 묻는 방식이 없습니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다."],
  ["omp", "yolo", "omp 설정대로 묻지 않고 실행합니다."],
  // It has said that it cannot be told.
  ["omp", null, "이 폴더의 omp 설정이나 프로필의 명령에 따라 묻지 않고 실행할 수 있습니다."],
  ["omp", "always-ask", undefined],
  ["omp", "write", undefined],
  ["omp", undefined, undefined],
])("%s with the permission %s in use", (tool, value, asConfigured) => {
  const permission = value === null ? { detail: "도구 설정대로" } : { value, detail: "" };
  const reported = value === undefined ? {} : { permission };
  const text = toolText(tool);
  expect(text.asConfigured(conversation("c", { tool, reported }))).toBe(asConfigured);
  expect(text.permission(conversation("c", { tool, reported }))).toBe(BASE);
});

/** The start window's choice is one too: it is kept as `chosen` and the tool opens with it. */
test.each<[string, string | undefined, string | undefined, string | undefined]>([
  ["nothing chosen", undefined, undefined, "omp 설정대로 묻지 않고 실행합니다."],
  ["chosen here", "yolo", "yolo", undefined],
  ["taken back, and omp still runs with it", undefined, "yolo", undefined],
  ["another one chosen, and omp not opened with it yet", "always-ask", "yolo", undefined],
])("omp runs without asking, %s", (_name, chosen, carried, asConfigured) => {
  const state = {
    tool: "omp",
    reported: { permission: { value: "yolo", detail: "yolo" } },
    chosen: chosen ? { permission: chosen } : {},
    carried: carried ? { permission: carried } : {},
  };
  expect(toolText("omp").asConfigured(conversation("c", state))).toBe(asConfigured);
});

test("an instruction that may have arrived cannot be looked for in their records", () => {
  const [opencode, antigravity] = [toolText("opencode"), toolText("antigravity")];
  expect([opencode.history, antigravity.history]).toEqual([false, false]);
  expect(opencode.resend).toBe("이미 대화에 들어갔을 수 있습니다. 다시 보내면 두 번 전해질 수 있습니다.");
  // It is not known of this one.
  expect(antigravity.resend).toBeUndefined();
  // Their records have numbers of their own.
  for (const text of [toolText("pi"), toolText("omp")]) expect([text.history, text.resend]).toEqual([false, undefined]);
});

test("the commands of OpenCode that only a terminal has are named", () => {
  expect(toolText("opencode").terminal).toBe("/init, /review, /goal, /automation은 터미널에서 쓸 수 있습니다.");
  for (const tool of ["antigravity", "pi", "omp"]) expect(toolText(tool).terminal).toBe(COMMON.terminal);
});
