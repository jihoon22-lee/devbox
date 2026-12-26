import { type ReactNode, useId } from "react";
import type { ChatSupport, Rights, SettingKey } from "../../../rpc/gen/rpc";
import type { Choice } from "../../../ui";
import s from "../Agents.module.css";
import { SettingMenu } from "../chat/SettingPicker";
import { AS_SET, choicesOf, modelChoices, noChoice, ownNote, topic } from "../chat/settingView";
import { type ToolText, toolText } from "../chat/toolText";
import { shown } from "../chat/unseen";
import { wider } from "../delegation/delegationText";
import { fits, stepsFor } from "../delegation/pairs";
import { FIELD, valueName } from "./chatMode";
import { gone, SETTINGS, type StartChoice } from "./choices";

/** What can be chosen, or why nothing can. */
function listOf(key: SettingKey, support: ChatSupport | undefined, choice: StartChoice, text: ToolText) {
  if (support?.state !== "ready") return { choices: [], message: "도구를 확인한 뒤에 고를 수 있습니다." };
  const model = choice.model ?? null;
  if (key !== "permission") {
    const choices = key === "model" ? modelChoices(support, choice.effort) : choicesOf(key, support, model);
    return { choices, message: choices.length ? undefined : noChoice(key, support, model) };
  }
  // The folder's settings are not asked about yet: only the command can keep a permission from being chosen.
  const locked = support.permissions.length ? null : ("command" as const);
  const rights = { permissionLockedBy: locked, reported: {}, chosen: {}, carried: null };
  if (locked) return { choices: [], message: text.permission(rights) };
  const note = ownNote(rights, text);
  const choices = choicesOf(key, support, model).map((each) => (each.value === null ? { ...each, note } : each));
  return { choices, message: undefined };
}

/**
 * The model, the effort and the permission a conversation starts with. `tool`: as a conversation names it
 * (`ChatConversation.tool`).
 */
export function StartSettings({
  tool,
  support,
  choice,
  disabled,
  onChoose,
  parent,
}: {
  tool: string;
  support: ChatSupport | undefined;
  choice: StartChoice;
  disabled: boolean;
  /** A delegated target must choose an explicit permission within this limit. */
  parent?: Rights;
  onChoose(patch: Partial<StartChoice>): void;
}): ReactNode {
  const uid = useId();
  const text = toolText(tool);
  const missing = gone(choice, support);
  const pick = (key: SettingKey, value: string | null) => {
    const patch: Partial<StartChoice> = { [key]: value ?? undefined };
    // An effort the new model does not take. The permission stays as it was chosen.
    if (key === "model" && gone({ ...patch, effort: choice.effort }, support) === "effort") patch.effort = undefined;
    onChoose(patch);
  };
  return (
    <div className={s.settings}>
      {SETTINGS.map((key) => {
        const value = choice[key];
        const target = parent && key === "permission";
        const name = target && value === undefined ? "선택하세요" : valueName(key, value, support);
        const list = listOf(key, support, choice, text);
        const choices: Choice[] = list.choices
          .filter((each) => !target || each.value !== null)
          .map((each) => {
            const label = shown(each.label);
            if (!target) return { ...each, label };
            const child = stepsFor(support, each.value ?? undefined)?.child;
            if (fits(child, parent)) return { ...each, label };
            const why = child ? wider : "이 권한을 지금은 쓸 수 없습니다";
            return { ...each, label, disabled: true, note: [each.note, why].filter(Boolean).join(" ") };
          });
        // There is always a way back.
        if (!target && !choices.length && value !== undefined) choices.push({ value: null, label: AS_SET });
        const id = `${uid}-${key}`;
        return (
          <div key={key} className={s.field}>
            <span id={id}>{FIELD[key]}</span>
            <SettingMenu
              name={FIELD[key]}
              view={{
                choices,
                chosen: value ?? null,
                message: parent ? list.message?.replaceAll("고를", "선택할") : list.message,
              }}
              off={disabled}
              onChoose={(next) => pick(key, next)}
              className={`${s.control} ${s.setting}`}
              title={name}
              aria-labelledby={`${id} ${id}-value`}
              aria-describedby={missing === key ? `${id}-gone` : undefined}
            >
              <span id={`${id}-value`}>{name}</span>
            </SettingMenu>
            {missing === key && (
              <p id={`${id}-gone`} className={s.problem}>
                {topic(name)}{" "}
                {parent ? "지금 선택할 수 없습니다. 다시 선택하세요." : "지금 고를 수 없습니다. 다시 고르세요."}
              </p>
            )}
          </div>
        );
      })}
    </div>
  );
}
