import type { ChatConversation, PermissionLock } from "../../../rpc/gen/rpc";

/** What the screen says differently for each tool. */
export interface ToolText {
  /** Of the commands that need the tool's own screen. */
  terminal: string;
  /** Of what [지금 개입] does. */
  steer: string;
  /** Whether the tool's own record keeps our numbers, so that an instruction can be looked for in it. */
  history: boolean;
  /** What to know before an instruction whose delivery is not confirmed is sent again. */
  resend?: string;
  /** Why no permission can be chosen. One tool may have more than one reason. */
  permission(chat: ChatConversation): string;
  /** What has to be known while no permission is chosen: that the tool runs without asking. */
  asConfigured(chat: ChatConversation): string | undefined;
}

const COMMON: ToolText = {
  terminal: "로그인처럼 터미널 화면이 필요한 명령은 여기에 없습니다.",
  steer: "지금 답변에 이 지시를 보탭니다.",
  history: true,
  permission: () => "이 대화에서는 권한을 바꿀 수 없습니다. 도구 설정대로 실행합니다.",
  asConfigured: () => undefined,
};
const READ_AFTER = "쓰던 글이나 도는 명령이 끝나면 이 지시를 읽습니다.";
/** By what keeps a permission from being chosen. Nothing where one can be. */
const locked = ({ permissionLockedBy }: ChatConversation, words: Record<PermissionLock, string>) =>
  permissionLockedBy ? words[permissionLockedBy] : undefined;
/** Only what differs. */
const OWN: Record<string, Partial<ToolText>> = {
  claude: {
    steer: "도는 명령이 끝나면 이 지시를 보탭니다. 글만 쓰는 중이면 그 답이 끝난 뒤에 이어집니다.",
  },
  opencode: {
    terminal: "/init, /review, /goal, /automation은 터미널에서 쓸 수 있습니다.",
    steer: READ_AFTER,
    history: false,
    resend: "이미 대화에 들어갔을 수 있습니다. 다시 보내면 두 번 전해질 수 있습니다.",
    permission: (chat) =>
      locked(chat, {
        folder: "이 폴더의 설정이 승인을 대신할 수 있어 권한을 고를 수 없습니다.",
        // The daemon tells what holds it in `/etc/opencode` as `command` too.
        command:
          "프로필의 명령이나 이 PC의 OpenCode 설정(/etc/opencode)이 무엇을 먼저 물을지 정할 수 있어 권한을 고를 수 없습니다. 설정의 도구 프로필과 /etc/opencode를 확인해 보세요.",
      }) ?? COMMON.permission(chat),
    asConfigured: (chat) =>
      locked(chat, {
        folder: "이 폴더의 OpenCode 설정에 따라 묻지 않고 실행할 수 있습니다.",
        command: "프로필의 명령이나 이 PC의 OpenCode 설정(/etc/opencode)에 따라 묻지 않고 실행할 수 있습니다.",
      }),
  },
  antigravity: {
    steer: READ_AFTER,
    history: false,
    permission: (chat) =>
      locked(chat, {
        folder: "이 폴더의 훅이 승인을 대신할 수 있어 권한을 고를 수 없습니다.",
        command: "프로필의 명령에 적힌 대로 묻지 않고 실행합니다.",
      }) ?? COMMON.permission(chat),
    asConfigured: (chat) =>
      locked(chat, {
        folder: "이 폴더의 훅에 따라 묻지 않고 실행할 수 있습니다.",
        command: "프로필의 명령에 적힌 대로 묻지 않고 실행합니다.",
      }),
  },
};

/** `tool` is the conversation's (`ChatConversation.tool`). */
export const toolText = (tool: string): ToolText => ({ ...COMMON, ...OWN[tool] });
