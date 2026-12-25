import type { ChatConversation, PermissionLock } from "../../../rpc/gen/rpc";

/** What is known of the permissions: of a conversation, or before one starts. */
export type Rights = Pick<ChatConversation, "permissionLockedBy" | "reported" | "chosen" | "carried">;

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
  /** What to do about a tool that is not signed in. */
  signIn: string;
  /** Whether it is known which settings of a folder the tool reads, so that they can be spoken of. */
  folder: boolean;
  /** Why no permission can be chosen. One tool may have more than one reason. */
  permission(chat: Rights): string;
  /** What has to be known while no permission is chosen: that the tool runs without asking. */
  asConfigured(chat: Rights): string | undefined;
}

const COMMON: ToolText = {
  terminal: "로그인처럼 터미널 화면이 필요한 명령은 여기에 없습니다.",
  steer: "지금 답변에 이 지시를 보탭니다.",
  history: true,
  signIn: "새 터미널에서 로그인한 뒤 [재연결]을 누르세요.",
  folder: true,
  permission: () => "이 대화에서는 권한을 바꿀 수 없습니다. 도구 설정대로 실행합니다.",
  asConfigured: () => undefined,
};
const READ_AFTER = "쓰던 글이나 도는 명령이 끝나면 이 지시를 읽습니다.";
/** By what keeps a permission from being chosen. Nothing where one can be. */
const locked = ({ permissionLockedBy }: Rights, words: Record<PermissionLock, string>) =>
  permissionLockedBy ? words[permissionLockedBy] : undefined;
/** Said of a conversation, and before one is started. */
export const PI_UNASKED = "Pi에는 실행 전에 묻는 방식이 없습니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다.";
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
  pi: {
    steer: "도는 도구가 끝나면 이 지시를 보탭니다.",
    history: false,
    asConfigured: () => PI_UNASKED,
  },
  omp: {
    steer: "바로 보탭니다. 도는 명령은 멈추지 않고 배경에서 이어집니다.",
    history: false,
    asConfigured: ({ reported: { permission }, chosen, carried }) => {
      // Not told yet.
      if (!permission) return undefined;
      if (!permission.value) return "이 폴더의 omp 설정이나 프로필의 명령에 따라 묻지 않고 실행할 수 있습니다.";
      // What was chosen here is no setting of omp, also while omp still runs with a choice that was taken back.
      if (chosen.permission || carried?.permission) return undefined;
      return permission.value === "yolo" ? "omp 설정대로 묻지 않고 실행합니다." : undefined;
    },
  },
};

/** Of a tool the user registered, whose permissions nobody can name. */
export const OWN_RIGHTS = "이 도구의 권한은 도구 자신의 설정을 따릅니다. Devbox는 도구가 묻는 것만 보입니다.";
/** Only what holds for any tool: none of them has been looked at. */
const REGISTERED: Partial<ToolText> = {
  history: false,
  signIn: "터미널에서 이 도구에 로그인한 뒤 다시 시도해 주세요.",
  folder: false,
  permission: () => OWN_RIGHTS,
};

/** `tool` is the conversation's (`ChatConversation.tool`). */
export const toolText = (tool: string): ToolText => ({
  ...COMMON,
  ...(tool.startsWith("registered:") ? REGISTERED : OWN[tool]),
});
