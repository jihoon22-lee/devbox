import type { AgentMode, ChatSupport } from "../../../rpc/gen/rpc";

/** Whether a conversation would not have the rights the profile's command names, as far as is known. */
export const limitsRights = ({ ignored }: Extract<ChatSupport, { state: "ready" }>) =>
  !ignored || ignored.some((option) => option.rights);

/** The way to run that is chosen before the user chooses. `undefined`: the tool is still being asked. */
export function firstMode(support: ChatSupport | undefined, failed: boolean): AgentMode | undefined {
  if (failed) return "cli";
  if (!support) return undefined;
  if (support.state === "unsupported") return "cli";
  return support.state === "ready" && limitsRights(support) ? "cli" : "chat";
}

/** A conversation is chosen and the tool is not ready for one. */
export function blocksStart(mode: AgentMode, support: ChatSupport | undefined): boolean {
  return mode === "chat" && !!support && support.state !== "ready";
}
