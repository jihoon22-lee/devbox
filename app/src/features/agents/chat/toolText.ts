import type { ChatConversation } from "../../../rpc/gen/rpc";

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
/** Only what differs. */
const OWN: Record<string, Partial<ToolText>> = {
  claude: {
    steer: "도는 명령이 끝나면 이 지시를 보탭니다. 글만 쓰는 중이면 그 답이 끝난 뒤에 이어집니다.",
  },
};

/** `tool` is the conversation's (`ChatConversation.tool`). */
export const toolText = (tool: string): ToolText => ({ ...COMMON, ...OWN[tool] });
