import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { AgentMode, ChosenSettings } from "../../../rpc/gen/rpc";
import type { NoteTaskInfo } from "../../notes/noteTask";
import { safeStorage } from "../detail/storage";
import { choose, type KeptChoice, parseChoices, parseSettings } from "./choices";

/** Everything the new task form holds. */
export interface StartDraft {
  requestId: string;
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
  if (draft.chosen !== undefined) read.chosen = parseChoices(draft.chosen);
  if (draft.sentSettings !== undefined) read.sentSettings = parseSettings(draft.sentSettings);
  const { mode, modeFilled, profile } = read;
  return mode && !modeFilled && profile ? { ...read, ...choose(read, profile, { mode }) } : read;
}

const STORAGE_KEY = "devbox.startDraft";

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
      storage: safeStorage,
      partialize: (state) => ({ draft: state.draft }),
      merge: (saved, current) => ({
        ...current,
        draft: parseStartDraft((saved as { draft?: unknown } | null)?.draft),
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
    return useStartDraft.getState().draft;
  }
}

/** Leave only what was written by hand. The next start needs a new folder and request. */
export function detached(draft: Pick<StartDraft, "title" | "prompt">): StartDraft {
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
  };
}

export function forgetStart(ids: ReadonlySet<string>) {
  const saved = readStart();
  if (saved?.past && ids.has(saved.past.task)) useStartDraft.getState().save(detached(saved));
  else {
    const past = useStartDraft.getState().draft?.past;
    if (past && ids.has(past.task)) void useStartDraft.persist.rehydrate();
  }
}

/** A late answer must not replace another window's newer writing, even before its storage event. */
export function sameWriting(sent: StartDraft): boolean {
  const same = (other?: StartDraft) =>
    other?.requestId === sent.requestId &&
    other.prompt === sent.prompt &&
    other.title === sent.title &&
    other.profile === sent.profile;
  if (!same(useStartDraft.getState().draft)) return false;
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    return !saved || same(parseStartDraft(JSON.parse(saved)?.state?.draft));
  } catch {
    return true;
  }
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
