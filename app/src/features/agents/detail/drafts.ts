import { create } from "zustand";
import { persist } from "zustand/middleware";
import { wasDeleted } from "../history/deleted";
import { omit, safeStorage, stringMap } from "./storage";
import { writing } from "./writing";

export function appended(previous: string, text: string): string {
  return `${previous}${previous && !previous.endsWith("\n") ? "\n" : ""}${text}`;
}

/** Whether `draft` ends with `text` as words of their own, not with the end of a longer word. */
export const endsIn = (draft: string, text: string) =>
  draft.endsWith(text) && /(^|\s)$/.test(draft.slice(0, draft.length - text.length));

/**
 * `draft` with `text` at its end, a blank line between. Unlike `appendOnce` only an end that is
 * `text` counts as already there: a short instruction is often part of a longer draft.
 */
export function appendLast(draft: string, text: string): string {
  if (endsIn(draft, text)) return draft;
  const before = draft.replace(/\n+$/, "");
  return before ? `${before}\n\n${text}` : text;
}

/** What is known of a draft's first word: the command it is marked as, and where the word came from. */
export interface Mark {
  name?: string;
  origin: "typed" | "outside";
  /**
   * The name is from a list of commands that came after the text was written. That is no edit: the version
   * stays, and neither the storage nor another window is told.
   */
  late?: boolean;
}
export interface Draft {
  text: string;
  /** The name it is marked with. */
  command?: string;
  origin: Mark["origin"];
  late?: boolean;
  /** Another one after each change, wherever it came from. */
  version: number;
}

const NAME = "devbox.agentDrafts";
/** The value last taken from or successfully written to the shared store. */
const synchronized = new Map<string, string>();
const localEdits = new Map<string, number>();
/** An interrupt can outlive the box it was confirmed in. Only this window's
 * later writing allows its original, already confirmed words to go through. */
export const wroteHereSince = (id: string, version: number) => (localEdits.get(id) ?? 0) > version;
/** The drafts this window is composing (Korean input) in a text box right now. */
export const composingDrafts = new Set<string>();

interface Drafts {
  text: Record<string, string>;
  marks: Record<string, Mark>;
}
/** A reserved instruction that is being edited. `original`: the `contentKey` it had as the edit began. */
export interface QueueEditing {
  instruction: string;
  /** Version shown at the start of editing. Absent on older drafts. */
  version?: number;
  original: string;
  images?: string[];
  text: string;
  /** The command it was reserved as. */
  command?: string;
}
type Edits = Record<string, QueueEditing>;
export interface MoveCopy {
  text: string;
  owner: string;
}
type Moves = Record<string, MoveCopy>;
export const sameMove = (a?: MoveCopy, b?: MoveCopy) => !!a && !!b && a.owner === b.owner && a.text === b.text;

function moveMap(value: unknown): Moves {
  const moves: Moves = {};
  for (const [id, copy] of Object.entries((value ?? {}) as Record<string, Partial<MoveCopy> | string | null>)) {
    if (typeof copy === "string") moves[id] = { text: copy, owner: "" };
    else if (typeof copy?.text === "string" && typeof copy.owner === "string")
      moves[id] = { text: copy.text, owner: copy.owner };
  }
  return moves;
}
/** What is written and not sent, as it is stored. */
interface Stored extends Drafts {
  /** Shared across windows. Unlike the in-memory counter, this survives a reload. */
  stamps?: Record<string, string>;
  /** Reservations the daemon may have withdrawn while moving the task. */
  moves?: Moves;
  /** One for each task, once there was one. */
  edits?: Edits;
  /** A simultaneous edit made against the same saved row in the other window. */
  alternatives?: Edits;
}
/** What is behind `/name` at the start of a text, "" if nothing is. Nothing if the text starts with another word. */
export function behindName(text: string, name: string): string | undefined {
  const rest = text.startsWith(`/${name}`) ? text.slice(name.length + 1) : undefined;
  return rest && !/^\s/.test(rest) ? undefined : rest;
}
/** The first word, or the whole name the text is `marked` with: a name can have spaces in it. */
export const firstWord = (text: string, marked?: string): string =>
  marked !== undefined && behindName(text, marked) !== undefined ? `/${marked}` : (/^\S*/.exec(text)?.[0] ?? "");
export const sameMark = (a?: Mark, b?: Mark) => a?.name === b?.name && a?.origin === b?.origin && !a?.late === !b?.late;
export const samePictures = (a?: QueueEditing, b?: QueueEditing) =>
  JSON.stringify(a?.images ?? []) === JSON.stringify(b?.images ?? []);
export const sameEdit = (a?: QueueEditing, b?: QueueEditing) =>
  a?.instruction === b?.instruction &&
  a?.version === b?.version &&
  a?.original === b?.original &&
  a?.text === b?.text &&
  a?.command === b?.command &&
  samePictures(a, b);

/** The mark that holds for `text`. A first word like a command that nothing is known of was not typed here. */
function markOf(text: string, stored: Mark | undefined): Mark {
  if (!text.startsWith("/")) return { origin: "typed" };
  const { name, origin, late } = stored ?? { origin: "outside" };
  return name !== undefined && behindName(text, name) !== undefined ? { name, origin, late } : { origin };
}

function without<T>(all: Record<string, T>, id: string): Record<string, T> {
  const { [id]: _, ...others } = all;
  return others;
}
const withMark = (marks: Record<string, Mark>, id: string, mark: Mark | undefined) =>
  mark ? { ...marks, [id]: mark } : without(marks, id);

function markMap(value: unknown): Record<string, Mark> {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  const marks: Record<string, Mark> = {};
  for (const [id, mark] of Object.entries(value as Record<string, Partial<Mark> | null>)) {
    if (mark?.origin !== "typed" && mark?.origin !== "outside") continue;
    marks[id] = { origin: mark.origin, ...(typeof mark.name === "string" && !mark.late && { name: mark.name }) };
  }
  return marks;
}
function editMap(value: unknown): Edits {
  const edits: Edits = {};
  for (const [id, edit] of Object.entries((value ?? {}) as Record<string, Partial<QueueEditing> | null>)) {
    const { instruction, original, text, command, images, version } = edit ?? {};
    if (typeof instruction !== "string" || typeof original !== "string" || typeof text !== "string") continue;
    if (images !== undefined && (!Array.isArray(images) || !images.every((id) => typeof id === "string"))) continue;
    edits[id] = {
      instruction,
      ...(typeof version === "number" && Number.isSafeInteger(version) && { version }),
      original,
      text,
      ...(images && { images }),
      ...(typeof command === "string" && { command }),
    };
  }
  return edits;
}
/** Drafts stored before commands were marked have no `marks`. */
function draftsIn(state: unknown) {
  const { text, marks, stamps, moves, alternatives } = (state ?? {}) as Partial<Stored>;
  return {
    text: stringMap(text),
    marks: markMap(marks),
    stamps: stringMap(stamps),
    moves: moveMap(moves),
    alternatives: editMap(alternatives),
  };
}
function parsed(raw: string | null): Stored | undefined {
  try {
    if (raw === null) return undefined;
    const state = (JSON.parse(raw) as { state?: { edits?: unknown } | null } | null)?.state;
    return { ...draftsIn(state), edits: state?.edits ? editMap(state.edits) : undefined };
  } catch {
    return undefined;
  }
}

// `safeStorage` always exists: its getter does not throw.
const kept = safeStorage!;

export const useDrafts = create<
  Drafts & {
    stamps: Record<string, string>;
    moves: Moves;
    alternatives: Edits;
    revisions: Record<string, number>;
    /** Since which version of a draft the app only put texts behind it. Not there after any other change. */
    added: Record<string, number>;
    /** The mark stays while the first word does. `added`: only something behind the draft is new. */
    set: (id: string, text: string, added?: boolean, move?: MoveCopy) => void;
    /** Of an editor, which knows the mark. */
    write: (id: string, text: string, mark: Mark) => void;
    append: (id: string, text: string) => void;
    /** `append`, unless the draft already holds `text`: asking again adds no second copy. */
    appendOnce: (id: string, text: string) => void;
  }
>()(
  persist(
    (set, get) => {
      const put = (id: string, text: string, mark: Mark | undefined, more = false, move?: MoveCopy) => {
        const { added, revisions } = get();
        const version = revisions[id] ?? 0;
        localEdits.set(id, version + 1);
        set({
          text: { ...get().text, [id]: text },
          stamps: text ? { ...get().stamps, [id]: crypto.randomUUID() } : without(get().stamps, id),
          marks: withMark(get().marks, id, mark),
          revisions: { ...revisions, [id]: version + 1 },
          added: more ? { ...added, [id]: added[id] ?? version } : without(added, id),
        });
        const snapshot = get();
        void writing(() => store(id, snapshot, move));
      };
      return {
        text: {},
        stamps: {},
        moves: {},
        alternatives: {},
        marks: {},
        revisions: {},
        added: {},
        set: (id, text, added, move) => {
          const name = get().marks[id]?.name;
          const same = firstWord(text, name) === firstWord(get().text[id] ?? "", name);
          put(id, text, same ? get().marks[id] : undefined, added, move);
        },
        write: (id, text, mark) => {
          const now = draftOf(id);
          // What another window sent, or still holds, must not look edited.
          if (mark.late && now.origin === "typed" && now.text === text) set({ marks: withMark(get().marks, id, mark) });
          else put(id, text, mark);
        },
        append: (id, text) => {
          get().set(id, appended(get().text[id] ?? "", text), true);
        },
        appendOnce: (id, text) => {
          if (!(get().text[id] ?? "").includes(text)) get().append(id, text);
        },
      };
    },
    {
      name: NAME,
      // Only `store` writes: all that this window holds would put back old texts of the other tasks.
      storage: { ...kept, setItem: () => {} },
      merge: (saved, current) => {
        const drafts = draftsIn(saved);
        synchronized.clear();
        localEdits.clear();
        for (const [id, value] of Object.entries(drafts.text)) synchronized.set(id, value);
        return { ...current, ...drafts };
      },
    },
  ),
);

/** Nothing if the storage holds nothing that can be read. */
function stored(): Stored | undefined {
  try {
    return parsed(localStorage.getItem(NAME));
  } catch {
    return undefined;
  }
}
/** An empty draft is no entry: it would stay for good, of each task there ever was. */
function filled<T>(all: Record<string, T>, text: Record<string, string>): Record<string, T> {
  return Object.fromEntries(Object.entries(all).filter(([id]) => text[id]));
}

/** A reply can arrive before the storage event of a newer edit. */
export function latestDraft(id: string): string {
  const here = draftOf(id).text;
  let shared: string;
  try {
    const raw = localStorage.getItem(NAME);
    const saved = parsed(raw);
    if (raw !== null && !saved) return here;
    shared = saved?.text[id] ?? "";
  } catch {
    return here;
  }
  const before = synchronized.get(id) ?? "";
  if (here === before && !composingDrafts.has(id)) return shared;
  if (!shared || shared === before || here.startsWith(shared)) return here;
  return shared.startsWith(here) ? shared : appendLast(here, shared);
}
/** Changes what is stored of one draft and leaves the others as another window may have written them. */
function store(id: string, { text, marks, stamps }: Stored, move?: MoveCopy) {
  if (wasDeleted(id)) return;
  let others: Stored;
  try {
    const raw = localStorage.getItem(NAME);
    const prior = parsed(raw);
    if (raw !== null && !prior) return;
    others = prior ?? { text, marks, stamps };
  } catch {
    return;
  }
  const texts = { ...others.text, [id]: text[id] ?? "" };
  const state: Stored = {
    ...others,
    text: filled(texts, texts),
    stamps: filled({ ...others.stamps, [id]: stamps?.[id] ?? "" }, texts),
    marks: filled(withMark(others.marks, id, marks[id]), texts),
  };
  if (!Object.keys(state.stamps ?? {}).length) delete state.stamps;
  // Remove the recovery copy in the same atomic write that saves its words.
  if (move) {
    if (!state.moves || !sameMove(state.moves[id], move)) return false;
    state.moves = without(state.moves, id);
  }
  if (!Object.keys(state.moves ?? {}).length) delete state.moves;
  if (!Object.keys(state.alternatives ?? {}).length) delete state.alternatives;
  try {
    localStorage.setItem(NAME, JSON.stringify({ state, version: 0 }));
    synchronized.set(id, state.text[id] ?? "");
    if (move) useDrafts.setState({ moves: state.moves ?? {} });
    return true;
  } catch {
    // The unsaved local revision still belongs to this window.
  }
}

/** Called under the shared writing lock, before the first RPC. Never replace
 * a recovery copy whose fate another window has not acknowledged yet. */
export function reserveMove(id: string, copy?: MoveCopy): boolean {
  if (wasDeleted(id)) return false;
  try {
    const raw = localStorage.getItem(NAME);
    const saved = parsed(raw);
    if (raw !== null && !saved) return false;
    if (saved?.moves?.[id]) return sameMove(saved.moves[id], copy);
    if (!copy) return true;
    const moves = { ...saved?.moves, [id]: copy };
    const state = { text: {}, marks: {}, ...saved, moves };
    localStorage.setItem(NAME, JSON.stringify({ state, version: 0 }));
    if (!sameMove(stored()?.moves?.[id], copy)) return false;
    useDrafts.setState({ moves });
    return true;
  } catch {
    return false;
  }
}

export const moveOf = (id: string) => stored()?.moves?.[id];

export function dismissMove(id: string, copy: MoveCopy) {
  const state = stored();
  if (!state?.moves || !sameMove(state.moves[id], copy)) return false;
  state.moves = without(state.moves, id);
  try {
    localStorage.setItem(NAME, JSON.stringify({ state, version: 0 }));
    useDrafts.setState({ moves: state.moves });
    return true;
  } catch {
    return false;
  }
}

export const stampOf = (task: string) => {
  const { text, stamps } = useDrafts.getState();
  return text[task] ? stamps[task] : undefined;
};

/** Must be checked under the writing lock. The storage event for a different
 * revision (even with identical text) may still be in transit. */
export function sharedDraft(task: string): "same" | "changed" | "storage" {
  const { text, marks } = useDrafts.getState();
  try {
    const raw = localStorage.getItem(NAME);
    const saved = parsed(raw);
    if (raw !== null && !saved) return "storage";
    if (wasDeleted(task)) return "changed";
    if ((saved?.text[task] ?? "") !== (text[task] ?? "") || saved?.stamps?.[task] !== stampOf(task)) return "changed";
    const mark = text[task] ? marks[task] : undefined;
    return !mark?.late && !sameMark(saved?.marks[task], mark) ? "changed" : "same";
  } catch {
    return "storage";
  }
}

/** A moved task can drop the local quote parts only after the terminal draft reached storage. */
export const draftStored = (id: string, text: string) => stored()?.text[id] === text;

export const storedEdits = () => stored()?.edits ?? {};
export const otherEdits = () => stored()?.alternatives ?? {};
export const editStored = (id: string, edit: QueueEditing) => {
  const saved = stored();
  return sameEdit(saved?.edits?.[id], edit) || sameEdit(saved?.alternatives?.[id], edit);
};
/** Keep an edit written elsewhere since this box last read it, even before its storage event. */
export function storeEdit(task: string, edit: QueueEditing | undefined, before?: QueueEditing) {
  void writing(() => {
    if (wasDeleted(task)) return;
    try {
      const raw = localStorage.getItem(NAME);
      const saved = parsed(raw);
      if (raw !== null && !saved) return;
      const { edits = {}, alternatives = {}, ...others } = saved ?? { text: {}, marks: {} };
      const primary = edits[task];
      const second = alternatives[task];
      if (sameEdit(primary, before) || (!primary && edit)) {
        if (edit) edits[task] = edit;
        else if (second) {
          edits[task] = second;
          delete alternatives[task];
        } else delete edits[task];
      } else if (second && sameEdit(second, before)) {
        if (edit) alternatives[task] = edit;
        else delete alternatives[task];
      } else if (edit && !second && before && before.instruction === edit.instruction) {
        // The other writer changed our base before we saw its event. Keep
        // both versions even after both windows close.
        alternatives[task] = edit;
      } else return;
      if (sameEdit(edits[task], alternatives[task])) delete alternatives[task];
      const state: Stored = { ...others, edits, alternatives };
      localStorage.setItem(NAME, JSON.stringify({ state, version: 0 }));
      if (second || alternatives[task] || useDrafts.getState().alternatives[task]) useDrafts.setState({ alternatives });
    } catch {
      // Keep the independent local edit and require a durable copy on save.
    }
  });
}

/** The tasks something is written for here or in the storage. */
export function draftTasks(): string[] {
  const { text, marks, edits = {}, moves = {} } = stored() ?? { text: {}, marks: {} };
  return [useDrafts.getState().text, text, marks, edits, moves].flatMap((all) => Object.keys(all));
}
/** Takes away all that was written for these tasks, also an edit. Their records were deleted. */
export function dropDrafts(tasks: ReadonlySet<string>): void {
  for (const id of tasks) synchronized.delete(id);
  for (const id of tasks) localEdits.delete(id);
  useDrafts.setState(({ text, marks, stamps, moves, alternatives, revisions, added }) => ({
    text: omit(text, tasks),
    stamps: omit(stamps, tasks),
    moves: omit(moves, tasks),
    alternatives: omit(alternatives, tasks),
    marks: omit(marks, tasks),
    revisions: omit(revisions, tasks),
    added: omit(added, tasks),
  }));
  void writing(() => {
    const saved = stored();
    if (!saved) return;
    const { text, marks, stamps, edits, moves, alternatives } = saved;
    const state = {
      text: omit(text, tasks),
      marks: omit(marks, tasks),
      stamps: stamps && omit(stamps, tasks),
      edits: edits && omit(edits, tasks),
      moves: moves && omit(moves, tasks),
      alternatives: alternatives && omit(alternatives, tasks),
    };
    void kept.setItem(NAME, { state, version: 0 });
  });
}

/** The draft as an editor or a text box holds it. */
export function draftOf(task: string): Draft {
  const { text, marks, revisions } = useDrafts.getState();
  const own = (text[task] ?? "").replace(/\r\n?/g, "\n");
  const { name, origin, late } = markOf(own, marks[task]);
  return { text: own, command: name, origin, late, version: revisions[task] ?? 0 };
}

let edited = (_before: Edits, _after: Edits) => {};
/** `follow` is told what another window did to the stored edits. */
export function followEdits(follow: typeof edited) {
  edited = follow;
}

// Every window shows the same drafts, so that a text sent in one is not sent again from another. A box
// takes over a change only while it holds what was stored before: what was written here wins.
window.addEventListener("storage", (event) => {
  if (event.key !== NAME) return;
  const before: Stored = parsed(event.oldValue) ?? { text: {}, marks: {} };
  const after: Stored = parsed(event.newValue) ?? { text: {}, marks: {} };
  const { text, marks, stamps, revisions, added } = useDrafts.getState();
  const next = { text: { ...text }, marks, stamps: { ...stamps }, revisions: { ...revisions }, added };
  let changed = false;
  for (const id of new Set([...Object.keys(before.text), ...Object.keys(after.text)])) {
    const was = before.text[id] ?? "";
    const value = after.text[id] ?? "";
    const mark = after.marks[id];
    const stamp = after.stamps?.[id];
    if (was === value && sameMark(before.marks[id], mark) && before.stamps?.[id] === stamp) continue;
    const held = text[id] ?? "";
    if (
      wasDeleted(id) ||
      held !== was ||
      composingDrafts.has(id) ||
      (before.stamps?.[id] && before.stamps[id] !== stamps[id])
    )
      continue;
    if (held === value && sameMark(marks[id], mark) && stamps[id] === stamp) continue;
    synchronized.set(id, value);
    localEdits.delete(id);
    if (stamp) next.stamps[id] = stamp;
    else delete next.stamps[id];
    next.text[id] = value;
    next.marks = withMark(next.marks, id, mark);
    next.revisions[id] = (revisions[id] ?? 0) + 1;
    next.added = without(next.added, id);
    changed = true;
  }
  if (changed) useDrafts.setState(next);
  if (JSON.stringify(before.moves) !== JSON.stringify(after.moves))
    useDrafts.setState({ moves: stored()?.moves ?? {} });
  if (Object.keys(before.alternatives ?? {}).length || Object.keys(after.alternatives ?? {}).length)
    useDrafts.setState({ alternatives: otherEdits() });
  edited(before.edits ?? {}, after.edits ?? {});
});

/**
 * Instructions and failure logs on their way, by task or run. Outside the screen that sent them: a look at
 * another tab must not offer the same text again.
 */
export const useSending = create<{ keys: Record<string, boolean> }>(() => ({ keys: {} }));
export const markSending = (key: string, on: boolean) =>
  useSending.setState(({ keys }) => ({ keys: { ...keys, [key]: on } }));

/** Puts a text at the end of the draft: one that did not go or was taken back, or an answer that is quoted. */
export function putLast(task: string, text: string, now = useDrafts.getState().text[task] ?? ""): void {
  const drafts = useDrafts.getState();
  // A text on its way leaves the draft soon. The same words at its end are not this text.
  const apart = useSending.getState().keys[task] && now.trim();
  drafts.set(task, apart ? `${now.replace(/\n+$/, "")}\n\n${text}` : appendLast(now, text), true);
}

/**
 * Takes `text`, which went out with the draft of `version`, from the draft. What the app put behind it since stays. A
 * draft that was changed in any other way stays as it is.
 */
export function takeSent(task: string, text: string, version: number, stamp?: string): boolean {
  const shared = sharedDraft(task);
  if (shared === "storage") return false;
  if (composingDrafts.has(task) || shared !== "same") return true;
  const drafts = useDrafts.getState();
  const now = draftOf(task);
  if (now.version === version && stamp && stampOf(task) !== stamp) return true;
  const since = drafts.added[task];
  const held = now.text.trimStart();
  if (now.version !== version && (since === undefined || since > version || !held.startsWith(text))) return true;
  // Change memory only after storage accepted the new value. Otherwise the
  // status check after a reload still needs both the original and its number.
  const left = now.version === version ? "" : held.slice(text.length).replace(/^\s*\n/, "");
  const next = {
    text: { ...drafts.text, [task]: left },
    marks: withMark(drafts.marks, task, left ? { origin: "outside" } : undefined),
    stamps: left ? { ...drafts.stamps, [task]: crypto.randomUUID() } : without(drafts.stamps, task),
    added: without(drafts.added, task),
    revisions: { ...drafts.revisions, [task]: now.version + 1 },
  };
  if (!store(task, next)) return false;
  localEdits.delete(task);
  useDrafts.setState(next);
  return true;
}
