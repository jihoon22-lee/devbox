import type { AgentMode, ChatSupport, Hooks } from "../../../rpc/gen/rpc";
import { OWN_RIGHTS, PI_UNASKED } from "../chat/toolText";

export type Ready = Extract<ChatSupport, { state: "ready" }>;

/** Whether a conversation would not have the rights the profile's command names, as far as is known. */
const limitsRights = ({ ignored }: Ready) => !ignored || ignored.some((option) => option.rights);

/** What is known of the rights a conversation has, above all of those the profile's command names. */
export function rightsText(support: Ready, hooks: Hooks): string | undefined {
  const { ignored } = support;
  // The user registered the tool.
  if (hooks === "none") return OWN_RIGHTS;
  if (hooks === "pi") return PI_UNASKED;
  // Claude Code goes on with all that is not named here, so nothing dropped says nothing is lost.
  if (hooks === "claude" && !ignored?.length) return undefined;
  if (limitsRights(support)) return "대화에는 명령에 적은 권한이 아니라 Devbox가 정한 권한을 씁니다.";
  return hooks === "claude" ? "명령에 적은 나머지 권한은 대화에서도 그대로 씁니다." : undefined;
}

/** The way to run that is chosen before the user chooses. `undefined`: the tool is still being asked. */
export function firstMode(support: ChatSupport | undefined, failed: boolean): AgentMode | undefined {
  if (failed) return "cli";
  if (!support) return undefined;
  if (support.state === "unsupported" || support.state === "terminal") return "cli";
  return support.state === "ready" && limitsRights(support) ? "cli" : "chat";
}

/** A conversation is chosen and the tool is not ready for one. */
export function blocksStart(mode: AgentMode, support: ChatSupport | undefined): boolean {
  return mode === "chat" && !!support && support.state !== "ready";
}
