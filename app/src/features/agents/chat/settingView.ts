// What the head of a conversation says of one setting, and what can be chosen. The present value is what the
// tool told: the name of a chosen one stands nowhere in its place.
import type {
  Applies,
  ChatConversation,
  ChatModel,
  PendingState,
  PermissionChoice,
  SettingKey,
} from "../../../rpc/gen/rpc";
import type { Choice } from "../../../ui";
import type { Rights, ToolText } from "./toolText";
import type { Widening } from "./useAskFirst";

export type { SettingKey };

export interface SettingView {
  /** What the tool told. */
  now: string;
  /** What was chosen and is not in use yet. */
  next?: { label: string; how: "next" | "changing" | "confirm" };
  /** The line under the head. */
  below?: string;
  choices: Choice[];
  chosen: string | null;
  /** Above the list. Without choices: why there are none. */
  message?: string;
}

export const AS_SET = "도구 설정대로";
/** A chosen value should be in use, and the tool told nothing. */
const UNTOLD = "확인 전";
const REOPENS = "다시 열어 적용";
const HOW: Record<PendingState, "next" | "changing" | "confirm" | undefined> = {
  waiting: "next",
  asked: "changing",
  confirm: "confirm",
  // What was refused is not chosen any more. The status line tells of it.
  refused: undefined,
};
const EFFORT = new Map([
  ["off", "끔"],
  ["none", "끔"],
  ["minimal", "최소"],
  ["low", "낮음"],
  ["medium", "보통"],
  ["high", "높음"],
  ["xhigh", "아주 높음"],
  ["max", "최대"],
  ["default", "기본"],
  ["", "없음"],
]);
export const effortText = (value: string): string => EFFORT.get(value) ?? value;

/** How the last letter of a name ends as it is read: 0 for a vowel, 8 for ㄹ. Latin letters count as vowels. */
function ending(name: string): number {
  const last = name.at(-1) ?? "";
  const code = (/\d/.test(last) ? "영일이삼사오육칠팔구"[Number(last)]! : last).charCodeAt(0) - 0xac00;
  return code >= 0 && code < 11172 ? code % 28 : 0;
}
export const topic = (name: string) => `${name}${ending(name) ? "은" : "는"}`;
export const subject = (name: string) => `${name}${ending(name) ? "이" : "가"}`;
const object = (name: string) => `${name}${ending(name) ? "을" : "를"}`;
const toward = (name: string) => (name === AS_SET ? name : `${name}${[0, 8].includes(ending(name)) ? "로" : "으로"}`);

const modelOf = (chat: ChatConversation, value: string | undefined) =>
  chat.models?.find((model) => model.value === value);
const permissionOf = (chat: ChatConversation, value: string | null | undefined) =>
  chat.permissions.find((choice) => choice.value === value);

function nameOf(chat: ChatConversation, key: SettingKey, value: string | null): string {
  if (value === null) return AS_SET;
  if (key === "effort") return effortText(value);
  return (key === "model" ? modelOf(chat, value) : permissionOf(chat, value))?.label ?? value;
}

/** The name of a value as it stands before "바꾸다". */
export const towardValue = (chat: ChatConversation, key: SettingKey, value: string | null): string =>
  toward(nameOf(chat, key, value));

function appliesTo({ applies, permissions }: ChatConversation, key: SettingKey, value: string | null): Applies {
  if (key !== "permission") return applies[key];
  return applies.permission[permissions.findIndex((choice) => choice.value === value)] ?? applies.permissionDefault;
}

const toldValue = ({ reported }: ChatConversation, key: SettingKey): string | undefined =>
  key === "permission" ? reported.permission?.value : reported[key];

/** The chosen value the tool works with. A change that is on its way to it has a row. */
function inUse(chat: ChatConversation, key: SettingKey, chosen: string | null, row: boolean): string | null {
  const settled = !row && chat.process === "on" && appliesTo(chat, key, chosen) !== "withInstruction";
  return settled || !chat.carried ? chosen : (chat.carried[key] ?? null);
}

/** `used`: the chosen value the tool works with. `undefined`: the tool told nothing. */
function toldName(chat: ChatConversation, key: SettingKey, used: string | null): string | undefined {
  const value = toldValue(chat, key);
  if (key !== "permission") return value === undefined ? undefined : nameOf(chat, key, value);
  const listed = permissionOf(chat, value)?.label;
  // In the tool's own words it is only said where it is not what was chosen.
  return listed ?? (used === null ? undefined : chat.reported.permission?.detail || undefined);
}

/** Whether a chosen value without a row goes along with what is sent next. The daemon keeps no row for those. */
function goesAlong(chat: ChatConversation, key: SettingKey, chosen: string | null): boolean {
  const opens = chat.process === "off" || chat.process === "starting";
  if (!opens && appliesTo(chat, key, chosen) !== "withInstruction") return false;
  return chosen !== toldValue(chat, key) && chosen !== (chat.carried?.[key] ?? null);
}

/** Whether `model` does not take the effort that is chosen. */
export function dropsEffort({ chosen }: Pick<ChatConversation, "chosen">, model: ChatModel | undefined): boolean {
  return !!model && chosen.effort !== undefined && !model.efforts.includes(chosen.effort);
}

/** What a tool offers. */
interface Offer {
  models?: ChatModel[] | null;
  permissions: PermissionChoice[];
}
const OWN: Choice = { value: null, label: AS_SET };
/** The model the efforts go by. `null`: the tool's own. */
const usedModel = ({ models }: Offer, model: string | null) =>
  models?.find((each) => (model === null ? each.isDefault : each.value === model));

/**
 * What can be chosen, the tool's own setting first. Nothing where the tool offers nothing. `model` is the
 * one in use: which efforts there are goes by it.
 */
export function choicesOf(key: SettingKey, from: Offer, model: string | null): Choice[] {
  const { models, permissions } = from;
  let offered: Choice[] | undefined;
  if (key === "model")
    offered = models?.map(({ value, label, isDefault }) => ({ value, label, ...(isDefault && { mark: "기본" }) }));
  else if (key === "permission")
    offered = permissions.map(({ value, label, note }) => ({ value, label, ...(note && { note }) }));
  else
    offered = usedModel(from, model)?.efforts.map((value) => {
      const label = effortText(value);
      return { value, label, ...(label !== value && { mark: value }) };
    });
  return offered?.length ? [OWN, ...offered] : [];
}

/** Why neither a model nor an effort can be chosen where `choicesOf` has none. */
export function noChoice(key: "model" | "effort", from: Offer, model: string | null): string {
  if (key === "model")
    return from.models ? "이 도구에서는 모델을 바꿀 수 없습니다." : "도구가 모델 목록을 알려 주면 고를 수 있습니다.";
  return usedModel(from, model) ? "이 모델에는 추론 수준이 없습니다." : "이 모델이 받는 추론 수준을 아직 모릅니다.";
}

/** The models, each that does not take the chosen effort with a word on it. */
export function modelChoices(from: Offer, effort: string | undefined): Choice[] {
  return choicesOf("model", from, null).map((choice) => {
    const model = choice.value === null ? undefined : usedModel(from, choice.value);
    if (!dropsEffort({ chosen: { effort } }, model)) return choice;
    return { ...choice, mark: [choice.mark, "추론은 도구 설정대로"].filter(Boolean).join(" · ") };
  });
}

type List = Pick<SettingView, "choices" | "message">;

function modelList(chat: ChatConversation): List {
  const choices = modelChoices(chat, chat.chosen.effort);
  return choices.length ? { choices } : { choices, message: noChoice("model", chat, null) };
}

function effortList(chat: ChatConversation): List {
  const used = chat.chosen.model ?? chat.reported.model ?? null;
  const choices = choicesOf("effort", chat, used);
  return choices.length ? { choices } : { choices, message: noChoice("effort", chat, used) };
}

/** What the tool's own permission means. */
export const ownNote = (chat: Rights, text: ToolText) => text.asConfigured(chat) ?? "도구 설정에 적힌 권한을 씁니다.";
const ownPermission = (chat: ChatConversation, text: ToolText): Choice => ({
  value: null,
  label: AS_SET,
  note: ownNote(chat, text),
  ...(chat.applies.permissionDefault === "reopen" && { mark: REOPENS }),
});

function permissionList(chat: ChatConversation, text: ToolText): List {
  const { permissions, chosen } = chat;
  if (!permissions.length) return { choices: [], message: text.permission(chat) };
  // The only one, and in use: choosing it would open the tool again and change nothing.
  if (permissions.length === 1 && !chosen.permission && toldValue(chat, "permission") === permissions[0]!.value)
    return { choices: [], message: permissions[0]!.note || text.permission(chat) };
  const [, ...choices] = choicesOf("permission", chat, null);
  return {
    choices: [
      ownPermission(chat, text),
      ...choices.map((choice) =>
        appliesTo(chat, "permission", choice.value) === "reopen" ? { ...choice, mark: REOPENS } : choice,
      ),
    ],
  };
}

function listOf(chat: ChatConversation, key: SettingKey, text: ToolText): List {
  if (key === "permission") return permissionList(chat, text);
  return key === "model" ? modelList(chat) : effortList(chat);
}

export function settingView(chat: ChatConversation, key: SettingKey, text: ToolText): SettingView {
  const chosen = chat.chosen[key] ?? null;
  const row = chat.pending.find((pending) => pending.key === key);
  const used = inUse(chat, key, chosen, !!row);
  const told = toldName(chat, key, used);
  const now = told ?? (used === null ? AS_SET : UNTOLD);
  const how = row ? HOW[row.state] : goesAlong(chat, key, chosen) ? "next" : undefined;
  const label = nameOf(chat, key, chosen);

  const { choices, message } = listOf(chat, key, text);
  // There is always a way back, also where the lists have changed since.
  if (!choices.length && chosen !== null)
    choices.push(key === "permission" ? ownPermission(chat, text) : { value: null, label: AS_SET });

  let below: string | undefined;
  if (!row && !how && chosen !== null && told !== undefined && chosen !== toldValue(chat, key))
    below = `고른 값은 ${label}인데 도구가 ${object(now)} 쓰고 있습니다.`;
  else if (key === "permission" && used === null) below = text.asConfigured(chat);
  return { now, next: how && { label, how }, below, choices, chosen, message };
}

/** The view in one line. */
export function settingText({ now, next }: SettingView): string {
  if (!next) return now;
  const from = now === UNTOLD ? now : `지금 ${now}`;
  if (next.how === "next") return `${from} · 다음 지시부터 ${next.label}`;
  return `${from} · ${toward(next.label)} ${next.how === "changing" ? "바꾸는 중…" : "바꾸려면 확인이 필요합니다"}`;
}

/** The permission that the daemon compares a new one with. */
function compared(chat: ChatConversation, text: ToolText): { name: string; value?: string } {
  const { now } = settingView(chat, "permission", text);
  const told = chat.reported.permission;
  const chosen = chat.chosen.permission;
  if (chat.process === "on") return { name: now, value: told ? told.value : chosen };
  // What an ended tool used allows nothing: the next opening goes by what is chosen.
  const name = nameOf(chat, "permission", chosen ?? null);
  const same = chosen === undefined || chosen === told?.value;
  return { name: same ? name : `${now} · 다음 지시부터 ${name}`, value: chosen };
}

/** What the user is asked with when the daemon says that the permission `value` allows more. */
export function widening(chat: ChatConversation, value: string | null, text: ToolText): Widening {
  const present = compared(chat, text);
  return {
    now: present.name,
    next: nameOf(chat, "permission", value),
    note: value === null ? `${ownNote(chat, text)} 지금보다 넓을 수 있습니다.` : permissionOf(chat, value)?.note,
    known: value === null || !!permissionOf(chat, present.value),
    requests: chat.requests.length > 0,
  };
}
