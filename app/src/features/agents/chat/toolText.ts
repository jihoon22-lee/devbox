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
}

const COMMON: ToolText = {
  terminal: "로그인처럼 터미널 화면이 필요한 명령은 여기에 없습니다.",
  steer: "지금 답변에 이 지시를 보탭니다.",
  history: true,
};
/** Only what differs. */
const OWN: Record<string, Partial<ToolText>> = {};

/** `tool` is the conversation's (`ChatConversation.tool`). */
export const toolText = (tool: string): ToolText => ({ ...COMMON, ...OWN[tool] });
