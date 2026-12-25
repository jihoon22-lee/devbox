// The values a start is made with. They are kept for each tool, by its profile: one tool never gets
// the value of another.
import type { AgentMode, ChatSupport, ChosenSettings, SettingKey } from "../../../rpc/gen/rpc";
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
 * The values of the last start with `tool`: of the project's own, else of a start without a project. They
 * are taken together. A cell the project's last start left to the tool is not filled from another place.
 */
export function lastChoice(projectId: string | undefined, tool: string): StartChoice {
  const kept = (projectId && entryOf(stored(projectId), tool)) || entryOf(stored(undefined), tool);
  return kept ? { ...(kept.mode && { mode: kept.mode }), ...parseSettings(kept) } : {};
}

/** Kept for this place only: what is allowed in one project is not brought to the others. */
export function rememberChoice(projectId: string | undefined, tool: string, choice: StartChoice): void {
  try {
    localStorage.setItem(keyOf(projectId), JSON.stringify({ ...stored(projectId), [tool]: choice }));
  } catch {
    /* Preference storage is optional. */
  }
}

/** The project whose last values a start goes by. */
export const placeOf = (draft: StartDraft) => (inProject(draft.kind) ? (draft.projectId ?? undefined) : undefined);

/** Whether a tool that has answered lists `value`. What is not known speaks against nothing. */
function listed(support: ChatSupport | undefined, key: SettingKey, value: string, model: string | undefined): boolean {
  if (support?.state !== "ready" || !support.models) return true;
  if (key === "permission") return support.permissions.some((choice) => choice.value === value);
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

/**
 * What the place remembers of a start. A terminal used none of the values, so those of the last
 * conversation stay. A way that nobody chose is not kept: the tool's answer decides again.
 */
export function startedWith(
  draft: StartDraft,
  tool: string,
  mode: AgentMode,
  settings: ChosenSettings | undefined,
): StartChoice {
  const last = lastChoice(placeOf(draft), tool);
  const chosen = chosenMode(draft, tool) ?? last.mode;
  return { ...(chosen && { mode: chosen }), ...(mode === "chat" ? settings : parseSettings(last)) };
}
