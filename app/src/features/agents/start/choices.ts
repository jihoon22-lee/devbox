// The values a start is made with. They are kept for each tool, by its profile: one tool never gets
// the value of another.
import type { AgentMode, ChatSupport, ChosenSettings, SettingKey } from "../../../rpc/gen/rpc";
import { fits, stepsFor, supportsDelegation } from "../delegation/pairs";
import type { StartDraft } from "./startDraft";
import { inProject } from "./startPlace";

/** A missing cell is the tool's own setting; of `mode`, the way that follows from the tool's answer. */
export interface StartChoice {
  mode?: AgentMode;
  model?: string;
  effort?: string;
  permission?: string;
}
/** A choice as it is kept. `null`: the tool's own setting was chosen, so no last value takes its place. */
export type KeptChoice = { mode?: AgentMode } & { [key in SettingKey]?: string | null };

export const SETTINGS: SettingKey[] = ["model", "effort", "permission"];

function parseChoice(value: unknown): KeptChoice | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const stored = value as Record<string, unknown>;
  const choice: KeptChoice = {};
  if (stored.mode === "cli" || stored.mode === "chat") choice.mode = stored.mode;
  for (const key of SETTINGS) {
    const cell = stored[key];
    if (typeof cell === "string" || cell === null) choice[key] = cell;
  }
  return choice;
}

/** What is stored of each tool. What has another shape counts as none. */
export function parseChoices(value: unknown): Record<string, KeptChoice> {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  return Object.fromEntries(
    Object.entries(value).flatMap(([tool, stored]) => {
      const choice = parseChoice(stored);
      return choice ? [[tool, choice]] : [];
    }),
  );
}

/** A tool's own entry: its name may be one that every object has. */
const entryOf = (choices: Record<string, KeptChoice> | undefined, tool: string): KeptChoice | undefined =>
  choices && Object.hasOwn(choices, tool) ? choices[tool] : undefined;

/** The three values that are set. */
export function parseSettings(value: unknown): ChosenSettings {
  const { mode: _, ...cells } = parseChoice(value) ?? {};
  return Object.fromEntries(Object.entries(cells).filter(([, cell]) => cell !== null));
}

const KEY = "devbox.startChoices";
const keyOf = (projectId: string | undefined) => (projectId ? `${KEY}.${projectId}` : KEY);
function stored(projectId: string | undefined): Record<string, KeptChoice> {
  try {
    return parseChoices(JSON.parse(localStorage.getItem(keyOf(projectId)) ?? "{}"));
  } catch {
    return {};
  }
}

/**
 * The last start with `tool`: the project's own, else one without a project. The three values are taken
 * together. A cell the project's last conversation left to the tool is not filled from another place.
 */
export function lastChoice(projectId: string | undefined, tool: string): StartChoice {
  const general = entryOf(stored(undefined), tool);
  const own = (projectId && entryOf(stored(projectId), tool)) || general;
  // Where only a terminal was started, nothing was said of the values.
  const values = own && SETTINGS.some((key) => key in own) ? own : general;
  return { ...(own?.mode && { mode: own.mode }), ...parseSettings(values) };
}

function write(projectId: string | undefined, tool: string, entry: KeptChoice): void {
  try {
    localStorage.setItem(keyOf(projectId), JSON.stringify({ ...stored(projectId), [tool]: entry }));
  } catch {
    /* Preference storage is optional. */
  }
}

/** Kept for this place only: what is allowed in one project is not brought to the others. */
export function rememberChoice(projectId: string | undefined, tool: string, choice: StartChoice): void {
  const { mode, model = null, effort = null, permission = null } = choice;
  write(projectId, tool, { mode, model, effort, permission });
}

/** The project whose last values a start goes by. */
export const placeOf = (draft: StartDraft) => (inProject(draft.kind) ? (draft.projectId ?? undefined) : undefined);

/** Whether a tool that has answered lists `value`. What is not known speaks against nothing. */
function listed(support: ChatSupport | undefined, key: SettingKey, value: string, model: string | undefined): boolean {
  if (support?.state !== "ready") return true;
  // The daemon knows these also where the tool did not tell its models.
  if (key === "permission") return support.permissions.some((choice) => choice.value === value);
  if (!support.models) return true;
  if (key === "model") return support.models.some((each) => each.value === value);
  const used = support.models.find((each) => (model === undefined ? each.isDefault : each.value === model));
  return !used || used.efforts.includes(value);
}

/** The way that was chosen by hand for `tool`. */
export const chosenMode = (draft: StartDraft, tool: string) => entryOf(draft.chosen, tool)?.mode;

/**
 * The values of `tool`: those chosen in this draft, else the last ones, as far as the tool still lists
 * them. A chosen one stays also when it is `gone`. `last`: as they were read before.
 */
export function choiceOf(
  draft: StartDraft,
  tool: string,
  support?: ChatSupport,
  last = lastChoice(placeOf(draft), tool),
): StartChoice {
  const own = entryOf(draft.chosen, tool) ?? {};
  const mode = own.mode ?? draft.mode ?? (support?.state === "unsupported" ? undefined : last.mode);
  const choice: StartChoice = mode ? { mode } : {};
  // In this order: which efforts there are goes by the model.
  for (const key of SETTINGS) {
    const kept = last[key];
    const still = kept !== undefined && listed(support, key, kept, choice.model) ? kept : null;
    // An effort may be an empty word.
    const value = own[key] === undefined ? still : own[key];
    if (value !== null) choice[key] = value;
  }
  // Resuming can keep the old model and effort when the arguments are absent.
  // Use only the defaults of the current list and of the selected model.
  if (draft.past && support?.state === "ready") {
    const model = support.models?.find((item) =>
      choice.model === undefined ? item.isDefault : item.value === choice.model,
    );
    if (model) {
      choice.model ??= model.value;
      if (model.defaultEffort !== undefined && model.efforts.includes(model.defaultEffort))
        choice.effort ??= model.defaultEffort;
    }
  }
  return choice;
}

/** The change that gives `tool` these values. A key that is there without a value chooses the tool's own setting. */
export function choose(draft: StartDraft, tool: string, patch: Partial<StartChoice>): Partial<StartDraft> {
  const next: KeptChoice = { ...entryOf(draft.chosen, tool) };
  for (const key of SETTINGS) if (key in patch) next[key] = patch[key] ?? null;
  if ("mode" in patch) next.mode = patch.mode;
  return {
    chosen: { ...draft.chosen, [tool]: next },
    // The way of the task that filled the form.
    ...("mode" in patch && { mode: undefined, modeFilled: undefined }),
  };
}

/** The first value the tool does not list any more. */
export function gone(choice: StartChoice, support: ChatSupport | undefined): SettingKey | undefined {
  return SETTINGS.find((key) => {
    const value = choice[key];
    return value !== undefined && !listed(support, key, value, choice.model);
  });
}

/** What goes along with a start. Only a conversation takes values, and none at all is not the same as empty ones. */
export function settingsOf(choice: StartChoice): ChosenSettings | undefined {
  const settings = parseSettings(choice);
  return choice.mode === "chat" && Object.keys(settings).length ? settings : undefined;
}

/** Only this conversation of this profile may take the targets shown in its draft. */
export function delegationOf(draft: StartDraft, tool: string, choice: StartChoice, support?: ChatSupport) {
  const pairs = choice.mode === "chat" && draft.delegation?.tool === tool ? draft.delegation.pairs : undefined;
  const parent = stepsFor(support, choice.permission)?.parent;
  const wrong =
    pairs?.filter(
      (pair) =>
        !supportsDelegation(support) ||
        !fits(pair.step, parent) ||
        pair.recheck ||
        pair.problem ||
        (pair.place.kind === "project" && pair.place.projectId !== draft.projectId),
    ).length ?? 0;
  return { pairs, wrong };
}

/** Keeps for its place what a start was made with, and nothing of another place that was not in view. */
export function rememberStart(
  draft: StartDraft,
  tool: string,
  mode: AgentMode,
  settings: ChosenSettings | undefined,
): void {
  const place = placeOf(draft);
  const own = entryOf(stored(place), tool);
  const pressed = chosenMode(draft, tool);
  if (mode === "chat") {
    // Values go with their way: without it they are lost when the tool cannot be asked. A way that
    // nobody chose is not kept: the tool's answer decides again.
    const meant = settings || pressed || lastChoice(place, tool).mode === mode;
    rememberChoice(place, tool, { ...settings, mode: meant ? mode : own?.mode });
  } else if (pressed) {
    // A terminal used none of the values, so those of the place's last conversation stay.
    write(place, tool, { ...own, mode });
  }
}
