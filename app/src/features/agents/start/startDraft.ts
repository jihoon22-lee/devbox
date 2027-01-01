import { hashKey } from "@tanstack/react-query";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { pairProblems } from "../../../rpc/agentMessages";
import type { AgentMode, ChosenSettings, CompletionCriterion } from "../../../rpc/gen/rpc";
import type { NoteTaskInfo } from "../../notes/noteTask";
import { type ContextRequest, parseContext } from "../context/model";
import { forNewTask } from "../criteria/model";
import type { PairDraft } from "../delegation/pairs";
import { safeStorage } from "../detail/storage";
import { choose, type KeptChoice, parseChoices, parseSettings } from "./choices";

/** Everything the new task form holds. */
export interface StartDraft {
  requestId: string;
  handover?: { from: string };
  /** alone means that we must ask, never that the user has agreed. */
  past?: { task: string; alone?: boolean };
  kind: "managed" | "directory" | "project" | "worktree";
  /** The folder of a `directory` start. */
  path: string;
  /** The project of `project` and `worktree`, the link of the others. */
  projectId: string | null;
  profile: string | null;
  prompt: string;
  title: string;
  baseBranch: string;
  /** The edited branch name; `null` while it follows the title. */
  branch: string | null;
  /** What was chosen by hand, by the profile of its tool. */
  chosen?: Record<string, KeptChoice>;
  delegation?: { tool: string; pairs: PairDraft[] };
  criteria?: CompletionCriterion[];
  context?: ContextRequest;
  invalidContext?: boolean;
  /** The way of the task that filled the form. It holds for the first tool and waits for its answer. */
  mode?: AgentMode;
  /** With `mode`. A draft of an earlier version also has a chosen one there. */
  modeFilled?: boolean;
  /** The way of a request whose answer did not arrive. Until the form changes, a retry sends it again. */
  sent?: AgentMode;
  /** The values that went with it. */
  sentSettings?: ChosenSettings;
  /** The number already made another task: the next change takes a new one. */
  reused?: boolean;
  truncated?: boolean;
  /** The note the instruction came from. */
  note?: NoteTaskInfo;
}

function isNote(value: unknown): value is NoteTaskInfo {
  const { title, whole, cut } = (value ?? {}) as Partial<Record<keyof NoteTaskInfo, unknown>>;
  if (typeof title !== "string" || typeof whole !== "boolean") return false;
  if (cut === undefined) return true;
  const { line, lines } = (cut ?? {}) as Record<string, unknown>;
  return typeof line === "number" && typeof lines === "number";
}

/** An unfinished draft may come from an older app or another window. */
function readDelegation(saved: StartDraft["delegation"]): StartDraft["delegation"] {
  if (!saved || typeof saved.tool !== "string" || !Array.isArray(saved.pairs) || !saved.pairs.length) return;
  const pairs: PairDraft[] = [];
  for (const pair of saved.pairs) {
    if (
      !pair ||
      typeof pair.name !== "string" ||
      typeof pair.profile !== "string" ||
      pair.confirm !== true ||
      typeof pair.shared !== "boolean" ||
      !pair.step ||
      !["reads", "edits", "all"].includes(pair.step) ||
      typeof pair.label !== "string" ||
      typeof pair.note !== "string"
    )
      return;
    const settings = parseSettings(pair.settings);
    if (!settings.permission || settings.model !== pair.settings.model || settings.effort !== pair.settings.effort)
      return;
    const { place, name, profile, step, label, note, shared } = pair;
    if (place?.kind === "project") {
      if (typeof place.projectId !== "string" || typeof place.baseBranch !== "string") return;
    } else if (place?.kind !== "folder" || typeof place.path !== "string") return;
    // The saved rejection belongs to this draft. Dropping it would also make this window
    // mistake its own write for another window's edit when the target is reviewed.
    const { problem, resolved, recheck } = pair;
    if (
      (problem !== undefined && (typeof problem !== "string" || !Object.hasOwn(pairProblems, problem))) ||
      (resolved !== undefined && typeof resolved !== "string") ||
      (recheck !== undefined && !["profile", "folder", "settings", "project", "permission"].includes(recheck))
    )
      return;
    pairs.push({
      name,
      profile,
      settings,
      step,
      label,
      note,
      place,
      shared,
      confirm: true,
      problem,
      resolved,
      recheck,
    });
  }
  return { tool: saved.tool, pairs };
}

const KINDS: string[] = ["managed", "directory", "project", "worktree"];
/** A stored value of another shape counts as none. */
function parseStartDraft(value: unknown): StartDraft | undefined {
  if (!value || typeof value !== "object") return;
  const draft = value as Record<string, unknown>;
  const text = (key: string) => typeof draft[key] === "string";
  const optional = (key: string) => draft[key] === null || text(key);
  if (!["requestId", "path", "prompt", "title", "baseBranch"].every(text)) return;
  if (!["projectId", "profile", "branch"].every(optional)) return;
  if (!KINDS.includes(draft.kind as string)) return;
  if (![draft.mode, draft.sent].every((way) => [undefined, "cli", "chat"].includes(way as string | undefined))) return;
  // Choices of another shape count as none: what the user wrote is not lost with them.
  const read = { ...(value as StartDraft), note: isNote(draft.note) ? draft.note : undefined };
  if (read.handover !== undefined) {
    if (
      read.past !== undefined ||
      !read.profile ||
      !read.handover ||
      typeof read.handover.from !== "string" ||
      !read.handover.from
    )
      return;
    read.handover = { from: read.handover.from };
  }
  if (read.past !== undefined) {
    const past = read.past;
    if (
      !past ||
      typeof past.task !== "string" ||
      (past.alone !== undefined && typeof past.alone !== "boolean") ||
      read.kind !== "directory" ||
      !read.profile ||
      read.sent === "cli"
    )
      return;
    // Older forms copied the title and path of the source.
    read.past = { task: past.task, alone: past.alone };
    read.path = "";
  }
  if (read.context !== undefined) {
    const context = parseContext(read.context);
    if (
      !context ||
      read.past ||
      (context.kind === "handover" ? !read.handover || read.handover.from !== context.origin : !!read.handover)
    ) {
      read.invalidContext = true;
      read.context = undefined;
    } else read.context = context;
  }
  if (draft.delegation !== undefined) read.delegation = readDelegation(read.delegation);
  if (draft.criteria !== undefined) read.criteria = forNewTask(draft.criteria);
  if (draft.chosen !== undefined) read.chosen = parseChoices(draft.chosen);
  if (draft.sentSettings !== undefined) read.sentSettings = parseSettings(draft.sentSettings);
  const { mode, modeFilled, profile } = read;
  return mode && !modeFilled && profile ? { ...read, ...choose(read, profile, { mode }) } : read;
}

const STORAGE_KEY = "devbox.startDraft";

// Failed writes belong to this window. Only a successful write advances its shared snapshot.
let unsaved: { base?: StartDraft; stored?: StartDraft } | undefined;

export function sameStart(a?: StartDraft, b?: StartDraft) {
  return hashKey([a]) === hashKey([b]);
}

export function startSnapshot() {
  if (unsaved) return unsaved;
  const saved = readStart();
  return { base: saved, stored: saved };
}

export function acceptStoredStart() {
  unsaved = undefined;
  void useStartDraft.persist.rehydrate();
}

/** The unfinished new task, kept on this PC until it starts or is emptied. */
export const useStartDraft = create<{ draft?: StartDraft; save(draft: StartDraft): void; clear(): void }>()(
  persist(
    (set) => ({
      draft: undefined,
      save: (draft) => set({ draft }),
      clear: () => set({ draft: undefined }),
    }),
    {
      name: STORAGE_KEY,
      storage: {
        ...safeStorage!,
        setItem(name, value) {
          try {
            localStorage.setItem(name, JSON.stringify(value));
            unsaved = undefined;
          } catch {
            unsaved = { base: readStart(), stored: useStartDraft.getState().draft };
          }
        },
      },
      partialize: (state) => ({ draft: state.draft }),
      merge: (saved, current) => ({
        ...current,
        draft: unsaved ? unsaved.stored : parseStartDraft((saved as { draft?: unknown } | null)?.draft),
      }),
    },
  ),
);

/** A storage event may still be on the way. */
export function readStart(): StartDraft | undefined {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? parseStartDraft(JSON.parse(raw)?.state?.draft) : undefined;
  } catch {
    return unsaved ? unsaved.base : useStartDraft.getState().draft;
  }
}

export function saveStart(draft: StartDraft | undefined, base: StartDraft | undefined) {
  if (draft) useStartDraft.getState().save(draft);
  else useStartDraft.getState().clear();
  if (unsaved) unsaved.base = base;
  return !unsaved;
}

/** Leave only what was written by hand. The next start needs a new folder and request. */
export function detached(draft: Pick<StartDraft, "title" | "prompt" | "criteria">): StartDraft {
  return {
    requestId: crypto.randomUUID(),
    kind: "directory",
    path: "",
    projectId: null,
    profile: null,
    baseBranch: "",
    branch: null,
    title: draft.title,
    prompt: draft.prompt,
    ...(draft.criteria && { criteria: forNewTask(draft.criteria) }),
  };
}

// An open form follows only the exact revision detached here, never an intervening writer.
type Detachment = (before: StartDraft, after: StartDraft) => void;
const detachments = new Set<Detachment>();
export function onStartDetached(listener: Detachment) {
  detachments.add(listener);
  return () => {
    detachments.delete(listener);
  };
}

// Deleting an origin cannot release a request id while a previous
// acceptance might still be looked up. Only detach after a definite miss.
export function startOrigin(draft?: Pick<StartDraft, "past" | "context" | "sent">) {
  return draft?.past?.task ?? (draft?.sent ? undefined : draft?.context?.origin);
}
export function forgetStart(ids: ReadonlySet<string>) {
  const saved = readStart();
  const local = unsaved?.stored;
  if (unsaved && local && ids.has(startOrigin(local) ?? "")) unsaved.stored = detached(local);
  if (saved && ids.has(startOrigin(saved) ?? "")) {
    if (!unsaved || sameStart(saved, unsaved.base)) {
      const next = unsaved ? unsaved.stored : detached(saved);
      if (saveStart(next, saved) && next) for (const listener of detachments) listener(saved, next);
      return;
    }
    // Another window's draft must lose its own reference without replacing our local revision.
    void safeStorage!.setItem(STORAGE_KEY, { state: { draft: detached(saved) }, version: 0 });
  }
  const origin = startOrigin(useStartDraft.getState().draft);
  if (origin && ids.has(origin)) void useStartDraft.persist.rehydrate();
}

// Another window (a note popout) writes the same key. Only the next opening reads it: an open form
// holds its own copy.
window.addEventListener("storage", (event) => {
  if (event.key !== STORAGE_KEY && event.key !== null) return;
  try {
    if (event.storageArea && event.storageArea !== localStorage) return;
  } catch {
    return;
  }
  void useStartDraft.persist.rehydrate();
});
