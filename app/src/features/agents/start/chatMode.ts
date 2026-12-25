import type {
  AgentMode,
  AgentPreset,
  ChatSupport,
  ChosenSettings,
  Hooks,
  SettingKey,
  ToolProfile,
} from "../../../rpc/gen/rpc";
import { AS_SET, effortText } from "../chat/settingView";
import { OWN_RIGHTS, PI_UNASKED } from "../chat/toolText";
import { shown } from "../chat/unseen";
import { toolLabel } from "../model";
import { SETTINGS } from "./choices";

export type Ready = Extract<ChatSupport, { state: "ready" }>;

/** Whether a conversation would not have the rights the profile's command names, as far as is known. */
export const limitsRights = ({ ignored }: Ready) => !ignored || ignored.some((option) => option.rights);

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

export const FIELD: Record<SettingKey, string> = { model: "모델", effort: "추론 수준", permission: "권한" };

/** The name of a value. One that the tool does not list, or has not told of, is called as it is. */
export function valueName(key: SettingKey, value: string | undefined, support: ChatSupport | undefined): string {
  if (value === undefined) return AS_SET;
  if (key === "effort") return shown(effortText(value));
  const ready = support?.state === "ready" ? support : undefined;
  const list = key === "model" ? ready?.models : ready?.permissions;
  return shown(list?.find((each) => each.value === value)?.label ?? value);
}

/** The three values in one line. The permission is always among them. */
export const settingsLine = (settings: ChosenSettings, support: ChatSupport | undefined): string =>
  SETTINGS.map((key) => `${FIELD[key]} ${valueName(key, settings[key], support)}`).join(" · ");

/** What a start profile holds. */
export type StartValues = Pick<AgentPreset, "profile" | "mode" | "settings">;
export const NO_TOOL = "도구를 찾을 수 없음";

/** The tool, the way and the values in one line. */
export function startText(
  { profile, mode, settings }: StartValues,
  profiles: ToolProfile[] | undefined,
  support: ChatSupport | undefined,
): string {
  const label = shown(toolLabel(profiles, profile));
  // Only a list that was read can say so.
  const tool = profiles && !profiles.some(({ id }) => id === profile) ? `${label}(${NO_TOOL})` : label;
  return mode === "chat" ? `${tool} · 대화 · ${settingsLine(settings, support)}` : `${tool} · 터미널`;
}
