import { create } from "zustand";
import { persist } from "zustand/middleware";
import { wasDeleted } from "../history/deleted";
import { type Base, finishWriting, keepPeer, pendingCopies, saveEdit, saveStatus, useDraftCopies } from "./draftCopies";
import {
  acceptedBeforeInput,
  acknowledgeInput,
  activeEditors,
  dropInput,
  ending,
  finishInput,
  type Input,
  recordInput,
  releaseEditor,
  type Syllable,
} from "./draftInput";
import {
  type Alternatives,
  appended,
  appendLast,
  checkedDrafts,
  type Draft,
  type Drafts,
  draftsIn,
  type Edits,
  editBase,
  filled,
  type Mark,
  type MoveCopy,
  type Moves,
  markOf,
  DRAFT_KEY as NAME,
  parsed,
  type QueueEditing,
  type Stored,
  sameMark,
  sameMove,
  stored,
  withMark,
  without,
} from "./draftStorage";
import { omit, safeStorage } from "./storage";
import { draftSaved, writing, writingNow } from "./writing";

export {
  appended,
  appendLast,
  behindName,
  type Draft,
  endsIn,
  firstWord,
  type Mark,
  type MoveCopy,
  type QueueEditing,
  sameEdit,
  sameMark,
  sameMove,
  samePictures,
} from "./draftStorage";

/** The value last taken from or successfully written to the shared store. */
const synchronized = new Map<string, Base>();
const localEdits = new Map<string, { version: number; order: number }>();
// A locked restore can publish a newer revision while an ordinary write is
// still in the Web Locks queue. Only a successful write supersedes it.
let serial = 0;
const published = new Map<string, number>();
const queued = (id: string) => (localEdits.get(id)?.order ?? 0) > (published.get(id) ?? 0);
// A failed readback can follow a successful insertion. Remember only the
// generated version and the size of the suffix until a retry can verify it.
const pendingAdditions = new Map<string, { stamp: string; length: number }>();
/** An interrupt can outlive the box it was confirmed in. Only this window's
 * later writing allows its original, already confirmed words to go through. */
export const wroteHereSince = (id: string, version: number) => (localEdits.get(id)?.version ?? 0) > version;
/** The drafts this window is composing (Korean input) in a text box right now. */
export const composingDrafts = new Set<string>();
const editing = (id: string) => composingDrafts.has(id) || queued(id) || pendingCopies.has(id);

/** Reconcile any reply or edit skipped while the editor was composing. */
export function finishEditorInput(id: string, input: Input) {
  const { text, version: revision } = draftOf(id);
  const now = { text, stamp: stampOf(id) };
  if (!releaseEditor(id, input, now, synchronized.get(id))) return;
  composingDrafts.delete(id);
  const stillHere = () => revision === draftOf(id).version && (!!text || pendingCopies.has(id));
  finishWriting(id, stillHere, () => {
    // A drop removes the revision while this callback waits for the lock.
    if (wasDeleted(id) || draftOf(id).version < revision) return;
    const seen = synchronized.get(id);
    const saved = finishInput(id, input, now, seen);
    if (revision !== draftOf(id).version) return;
    if (saved && "retry" in saved)
      return saveStatus(id, !store(id, useDrafts.getState(), { verify: true, ...saved.retry }));
    if (composingDrafts.has(id)) return;
    if (!saved) return saveStatus(id, !!text && (!input.saved || text !== input.text || text !== seen?.text));
    const stamp = saved.stamps?.[id];
    const value = saved.text[id] ?? "";
    const action = ending(input, now, { text: value, stamp, cleared: saved.cleared?.[id] }, seen?.text);
    if (action.append) return useDrafts.getState().set(id, action.append, saved);
    if (action.commit) return saveStatus(id, !store(id, useDrafts.getState(), { base: input, verify: true }));
    if (stamp && stamp === now.stamp && value === text && stamp !== seen?.stamp) synchronized.set(id, now);
    if (!action.adopt) return;
    pendingCopies.adopt(id);
    synchronized.set(id, { text: value, stamp });
    saveStatus(id, false);
    localEdits.delete(id);
    useDrafts.setState(({ text, marks, stamps, revisions, added }) => ({
      text: { ...text, [id]: value },
      marks: withMark(marks, id, saved.marks[id]),
      stamps: stamp ? { ...stamps, [id]: stamp } : without(stamps, id),
      revisions: { ...revisions, [id]: (revisions[id] ?? 0) + 1 },
      added: without(added, id),
    }));
  });
}

const kept = safeStorage!;

interface Change {
  base?: Base;
  consumed?: string;
  revert?: string;
  added?: boolean;
  move?: MoveCopy;
  composing?: Syllable;
}

export const useDrafts = create<
  Drafts & {
    stamps: Record<string, string>;
    moves: Moves;
    alternatives: Alternatives;
    revisions: Record<string, number>;
    /** Since which version of a draft the app only put texts behind it. Not there after any other change. */
    added: Record<string, number>;
    /** For an append, carry the snapshot read under the same lock as its words. */
    set: (id: string, text: string, after?: Stored, move?: MoveCopy) => void;
    /** Keep intermediate input durable without forgetting an attempt if composition is cancelled. */
    compose: (id: string, text: string, initial: Input) => void;
    /** Of an editor, which knows the mark. */
    write: (id: string, text: string, mark: Mark, initial?: Input) => void;
    append: (id: string, text: string) => void;
    /** `append`, unless the draft already holds `text`: asking again adds no second copy. */
    appendOnce: (id: string, text: string) => void;
  }
>()(
  persist(
    (set, get) => {
      const put = (id: string, text: string, mark: Mark | undefined, change: Change = {}) => {
        const { added, revisions, cliAttempts } = get();
        const version = revisions[id] ?? 0;
        const initial = change.composing?.initial;
        if (initial?.dropped) return;
        if (!initial)
          change.base = writingNow() ? localBase(id) : { text: get().text[id] ?? "", stamp: get().stamps[id] };
        const restored = initial?.text === text ? initial.stamp : undefined;
        const pending = { version: version + 1, order: ++serial };
        localEdits.set(id, pending);
        set({
          text: { ...get().text, [id]: text },
          stamps: text ? { ...get().stamps, [id]: restored ?? crypto.randomUUID() } : without(get().stamps, id),
          cliAttempts: cliAttempts?.[id] && cliAttempts[id] !== initial?.stamp ? without(cliAttempts, id) : cliAttempts,
          marks: withMark(get().marks, id, mark),
          revisions: { ...revisions, [id]: version + 1 },
          added: change.added ? { ...added, [id]: added[id] ?? version } : without(added, id),
        });
        const snapshot = get();
        const current = () => !initial && get().revisions[id] === pending.version;
        saveEdit(id, pending, (order) => store(id, snapshot, change, order), current);
      };
      const edit = (id: string, text: string, change: Change, after?: Stored) => {
        const { mark, added } = editBase(id, text, get(), after, !!localBase(id));
        put(id, text, mark, { ...change, added });
      };
      const append = (id: string, text: string, once = false) => {
        finishWriting(
          id,
          () => !wasDeleted(id),
          () => {
            const saved = checkedDrafts();
            const current = saved && checkedDraft(id, saved);
            if (current === undefined) return saveStatus(id, true);
            if (!once || !current.includes(text)) get().set(id, appended(current, text), saved);
          },
        );
      };
      return {
        text: {},
        stamps: {},
        moves: {},
        alternatives: {},
        marks: {},
        revisions: {},
        added: {},
        set: (id, text, after, move) => edit(id, text, { move }, after),
        compose: (id, text, initial) => {
          const previous = { text: get().text[id] ?? "", stamp: get().stamps[id] };
          edit(id, text, { composing: { initial, previous } });
        },
        write: (id, text, mark, initial) => {
          const now = draftOf(id);
          const previous = { text: get().text[id] ?? "", stamp: get().stamps[id] };
          // What another window sent, or still holds, must not look edited.
          if (mark.late && now.origin === "typed" && now.text === text) set({ marks: withMark(get().marks, id, mark) });
          else put(id, text, mark, initial ? { composing: { initial, previous } } : {});
        },
        append: (id, text) => append(id, text),
        appendOnce: (id, text) => append(id, text, true),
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
        for (const [id, text] of Object.entries(drafts.text)) synchronized.set(id, { text, stamp: drafts.stamps[id] });
        return { ...current, ...drafts };
      },
    },
  ),
);

/** A reply can arrive before the storage event of a newer edit. */
export const latestDraft = (id: string) => checkedDraft(id) ?? draftOf(id).text;

/** A local edit can be ahead of its queued write. Keep a peer's unseen branch separate. */
function localBase(id: string): Base | undefined {
  const base = synchronized.get(id) ?? { text: "" };
  if (editing(id)) return base;
  const { text, stamps } = useDrafts.getState();
  return (text[id] ?? "") !== base.text || stamps[id] !== base.stamp ? base : undefined;
}
export function checkedDraft(id: string, saved = checkedDrafts()): string | undefined {
  if (saved) return localBase(id) ? draftOf(id).text : (saved.text[id] ?? "");
}

/** Called inside the writing lock. Publish the combined text only once its
 * write is verified, so that retrying a failed insertion cannot repeat it. */
export function appendQuote(
  id: string,
  text: string,
  fits: (next: string) => boolean,
  join = appended,
): "added" | "tooLong" | "storage" | "closed" {
  if (wasDeleted(id)) return "closed";
  if (composingDrafts.has(id)) return "storage";
  const saved = checkedDrafts();
  if (!saved) return "storage";
  const base = localBase(id);
  const before = base ? draftOf(id).text : (saved.text[id] ?? "");
  const pending = pendingAdditions.get(id);
  const retry =
    pending &&
    pending.stamp === saved.stamps?.[id] &&
    before === saved.text[id] &&
    pending.length === text.length &&
    before.endsWith(text);
  const joined = retry ? before : join(before, text);
  if (!fits(joined)) return "tooLong";
  const stamp = retry ? pending.stamp : crypto.randomUUID();
  const drafts = useDrafts.getState();
  const version = drafts.revisions[id] ?? 0;
  const { mark, added } = editBase(id, joined, drafts, saved, !!base);
  const next = {
    text: { ...drafts.text, [id]: joined },
    marks: withMark(drafts.marks, id, before ? mark : undefined),
    stamps: { ...drafts.stamps, [id]: stamp },
    cliAttempts: drafts.cliAttempts && without(drafts.cliAttempts, id),
    added: added ? { ...drafts.added, [id]: drafts.added[id] ?? version } : without(drafts.added, id),
    revisions: { ...drafts.revisions, [id]: version + 1 },
  };
  if (!store(id, next, { verify: true, base })) {
    pendingAdditions.set(id, { stamp, length: text.length });
    return "storage";
  }
  localEdits.set(id, { version: version + 1, order: 0 });
  useDrafts.setState(next);
  return "added";
}
/** Changes what is stored of one draft and leaves the others as another window may have written them. */
function store(
  id: string,
  { text, marks, stamps, cliAttempts }: Stored,
  { move, composing, verify, base, consumed, revert }: Change & { verify?: boolean } = {},
  order = ++serial,
) {
  if (wasDeleted(id) || (published.get(id) ?? 0) > order) return;
  let others: Stored;
  let cleared = false;
  try {
    const raw = localStorage.getItem(NAME);
    const prior = parsed(raw);
    if (raw !== null && !prior) return;
    cleared = !!composing && !!acceptedBeforeInput(id, prior, composing);
    // Do not restore a cancelled edit over another window's newer draft or acknowledgement.
    if (
      composing &&
      !cleared &&
      (prior?.stamps?.[id] !== composing.previous.stamp || (prior?.text[id] ?? "") !== composing.previous.text)
    )
      return false;
    others = prior ?? { text, marks, stamps, cliAttempts };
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
  const current = (localEdits.get(id)?.order ?? 0) <= order;
  keepPeer(id, state, others, base, synchronized.get(id), current);
  recordInput(state, id, composing?.initial, cleared, others, revert);
  if (consumed) state.cleared = { ...state.cleared, [id]: consumed };
  const attempt = state.cliAttempts?.[id];
  if (attempt && attempt !== state.stamps?.[id] && attempt !== composing?.initial.stamp && state.cliAttempts)
    state.cliAttempts = without(state.cliAttempts, id);
  if (!Object.keys(state.cliAttempts ?? {}).length) delete state.cliAttempts;
  if (state.cliReceipts?.[id] && !state.cliAttempts?.[id]) {
    state.cliReceipts = without(state.cliReceipts, id);
    if (!Object.keys(state.cliReceipts).length) delete state.cliReceipts;
  }
  // Remove the recovery copy in the same atomic write that saves its words.
  if (move) {
    if (!state.moves || !sameMove(state.moves[id], move)) return false;
    state.moves = without(state.moves, id);
  }
  if (!Object.keys(state.moves ?? {}).length) delete state.moves;
  if (!Object.keys(state.alternatives ?? {}).length) delete state.alternatives;
  try {
    if (!pendingCopies.write(id, state, verify, composing?.initial, current)) return false;
    pendingAdditions.delete(id);
    published.set(id, order);
    synchronized.set(id, { text: state.text[id] ?? "", stamp: state.stamps?.[id] });
    if (others.copies !== state.copies) useDraftCopies.setState({ copies: state.copies ?? {} });
    saveStatus(id, false);
    if (move) useDrafts.setState({ moves: state.moves ?? {} });
  } catch {
    // The unsaved local revision still belongs to this window.
    return;
  }
  draftSaved(id);
  return true;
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

export const stampOf = (id: string) => (useDrafts.getState().text[id] ? useDrafts.getState().stamps[id] : undefined);

/** Must be checked under the writing lock. The storage event for a different
 * revision (even with identical text) may still be in transit. */
export function sharedDraft(task: string, settling?: { stamp?: string }): "same" | "changed" | "storage" {
  const { text, marks } = useDrafts.getState();
  const saved = checkedDrafts();
  if (!saved) return "storage";
  if (wasDeleted(task)) return "changed";
  // A later CLI submission may own both the original words and the quote appended to them.
  const attempted = saved.cliAttempts?.[task];
  if (settling && attempted && attempted !== settling.stamp) return "changed";
  if ((saved.text[task] ?? "") !== (text[task] ?? "") || saved.stamps?.[task] !== stampOf(task)) return "changed";
  const mark = text[task] ? marks[task] : undefined;
  return !mark?.late && !sameMark(saved.marks[task], mark) ? "changed" : "same";
}

/** A moved task can drop the local quote parts only after the terminal draft reached storage. */
export const draftStored = (id: string, text: string) => stored()?.text[id] === text;

export { editStored, otherEdits, storedEdits } from "./editStorage";

import { writeEdit } from "./editStorage";
export function storeEdit(task: string, edit: QueueEditing | undefined, before?: QueueEditing) {
  return writeEdit(
    (alternatives) => {
      if (alternatives[task] || useDrafts.getState().alternatives[task]) useDrafts.setState({ alternatives });
    },
    task,
    edit,
    before,
  );
}

/** The tasks something is written for here or in the storage. */
export function draftTasks(): string[] {
  const { text, marks, edits, moves, cliAttempts, copies, inputs, cleared } = stored() ?? { text: {}, marks: {} };
  const all = [useDrafts.getState().text, text, marks, edits, moves, cliAttempts, copies, inputs, cleared];
  return all.flatMap((rows) => Object.keys(rows ?? {})).concat(pendingCopies.tasks());
}
/** Takes away all that was written for these tasks, also an edit. Their records were deleted. */
export function dropDrafts(tasks: ReadonlySet<string>): void {
  useDraftCopies.setState(({ copies, failed }) => ({ copies: omit(copies, tasks), failed: omit(failed, tasks) }));
  for (const entries of [composingDrafts, synchronized, published, pendingAdditions, localEdits])
    for (const id of tasks) entries.delete(id);
  for (const id of tasks) dropInput(id);
  useDrafts.setState(({ text, marks, stamps, cliAttempts, moves, alternatives, revisions, added }) => ({
    text: omit(text, tasks),
    stamps: omit(stamps, tasks),
    cliAttempts: cliAttempts && omit(cliAttempts, tasks),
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
      copies: saved.copies && omit(saved.copies, tasks),
      inputs: saved.inputs && omit(saved.inputs, tasks),
      inputOwners: saved.inputOwners && omit(saved.inputOwners, tasks),
      inputParents: saved.inputParents && omit(saved.inputParents, tasks),
      cleared: saved.cleared && omit(saved.cleared, tasks),
      marks: omit(marks, tasks),
      stamps: stamps && omit(stamps, tasks),
      cliAttempts: saved.cliAttempts && omit(saved.cliAttempts, tasks),
      cliReceipts: saved.cliReceipts && omit(saved.cliReceipts, tasks),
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
  // An empty draft can still have a composition marker that affects recovery of a quote.
  const ids = [before.text, after.text, before.inputs, after.inputs].flatMap((all) => Object.keys(all ?? {}));
  for (const id of new Set(ids)) {
    const was = before.text[id] ?? "";
    const value = after.text[id] ?? "";
    const mark = after.marks[id];
    const stamp = after.stamps?.[id];
    if (was === value && sameMark(before.marks[id], mark) && before.stamps?.[id] === stamp) {
      // Finishing a syllable can change only whether the saved text covers a recovery copy.
      if (before.inputs?.[id] !== after.inputs?.[id]) draftSaved(id);
      continue;
    }
    const held = text[id] ?? "";
    const input = activeEditors.get(id);
    if (input && !value && was && before.stamps?.[id]) input.cleared = before.stamps[id];
    if (wasDeleted(id)) continue;
    if (
      held !== was ||
      editing(id) ||
      (before.stamps?.[id] && before.stamps[id] !== stamps[id]) ||
      (held === value && sameMark(marks[id], mark) && stamps[id] === stamp)
    ) {
      // The editor keeps its branch. The shared draft may no longer hold a recovery copy.
      draftSaved(id);
      continue;
    }
    synchronized.set(id, { text: value, stamp });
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
  pendingCopies.observe(before, after, stamps);
  if (JSON.stringify(before.cliAttempts) !== JSON.stringify(after.cliAttempts))
    useDrafts.setState({ cliAttempts: stored()?.cliAttempts });
  if (JSON.stringify(before.moves) !== JSON.stringify(after.moves))
    useDrafts.setState({ moves: stored()?.moves ?? {} });
  if (Object.keys(before.alternatives ?? {}).length || Object.keys(after.alternatives ?? {}).length)
    useDrafts.setState({ alternatives: stored()?.alternatives ?? {} });
  edited(before.edits ?? {}, after.edits ?? {});
});

/**
 * Instructions and failure logs on their way, by task or run. Outside the screen that sent them: a look at
 * another tab must not offer the same text again.
 */
export const useSending = create<{ keys: Record<string, boolean> }>(() => ({ keys: {} }));
export const markSending = (key: string, on: boolean) =>
  useSending.setState(({ keys }) => ({ keys: { ...keys, [key]: on } }));

// A text on its way leaves the draft soon. The same words at its end are not this text.
function withLast(task: string, now: string, text: string) {
  return useSending.getState().keys[task] && now.trim()
    ? `${now.replace(/\n+$/, "")}\n\n${text}`
    : appendLast(now, text);
}

/** Keep the start dialog and the other task independent until the joined draft is durable. */
export function continueInDraft(task: string, text: string) {
  const join = (now: string) => withLast(task, now, text);
  return writing(() => appendQuote(task, text, () => true, join) === "added");
}

/** Puts a text at the end of the draft: one that did not go or was taken back, or an answer that is quoted. */
export function putLast(task: string, text: string, checked?: Stored): void {
  const locked = writingNow();
  void writing(() => {
    const saved = locked && checked ? checked : checkedDrafts();
    const now = saved && checkedDraft(task, saved);
    if (now !== undefined && !wasDeleted(task)) useDrafts.getState().set(task, withLast(task, now, text), saved);
  });
}

/**
 * Takes `text`, which went out with the draft of `version`, from the draft. What the app put behind it since stays. A
 * draft that was changed in any other way stays as it is.
 */
export function takeSent(task: string, text: string, version: number, stamp?: string): boolean {
  const handled = acknowledgeInput(task, stamp, synchronized.get(task), stampOf(task));
  if (handled !== undefined) return handled;
  const shared = sharedDraft(task, { stamp });
  if (shared === "storage") return false;
  if (composingDrafts.has(task) || shared !== "same") return true;
  const drafts = useDrafts.getState();
  const now = draftOf(task);
  if (now.version === version && stamp && stampOf(task) !== stamp) return true;
  const since = drafts.added[task];
  const held = now.text.trimStart();
  const exact = now.version === version || (stamp && stampOf(task) === stamp && held.trimEnd() === text.trim());
  if (!exact && (since === undefined || since > version || !held.startsWith(text))) return true;
  // Change memory only after storage accepted the new value. Otherwise the
  // status check after a reload still needs both the original and its number.
  const left = exact ? "" : held.slice(text.length).replace(/^\s*\n/, "");
  const next = {
    text: { ...drafts.text, [task]: left },
    marks: withMark(drafts.marks, task, left ? { origin: "outside" } : undefined),
    stamps: left ? { ...drafts.stamps, [task]: crypto.randomUUID() } : without(drafts.stamps, task),
    cliAttempts: drafts.cliAttempts && without(drafts.cliAttempts, task),
    added: without(drafts.added, task),
    revisions: { ...drafts.revisions, [task]: now.version + 1 },
  };
  if (!store(task, next, { verify: true, consumed: stamp ?? stampOf(task) })) return false;
  localEdits.delete(task);
  useDrafts.setState(next);
  return true;
}
