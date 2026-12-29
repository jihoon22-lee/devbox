import { create } from "zustand";
import type { Input } from "./draftInput";
import {
  checkedDrafts,
  DRAFT_KEY,
  type DraftCopies,
  type MoveCopy,
  type Stored,
  sameMove,
  stored,
  without,
} from "./draftStorage";
import { writing } from "./writing";

export type Base = {
  text: string;
  stamp?: string;
  accepted?: boolean;
  /** Local edits can advance several times before a successful write replaces this snapshot. */
  retry?: {
    owner: string;
    original?: string;
    /** Never reconstruct a saved copy after a user dismissed it. */
    displaced?: "stored" | { text: string };
    accepted?: boolean;
  };
};
export const useDraftCopies = create<{
  copies: DraftCopies;
  failed: Record<string, boolean>;
  waiting: Map<string, ReadonlyMap<string, string>>;
}>(() => ({
  copies: stored()?.copies ?? {},
  failed: {},
  waiting: new Map(),
}));

// Merely adopting another window's draft cannot settle an unsaved selection.
// A matching copy, a receipt or a task deletion can.
const waiting = () => useDraftCopies.getState().waiting;
export const pendingCopies = {
  has: (id: string) => waiting().has(id),
  tasks: () => [...waiting().keys()],
  remember(id: string, stamp: string, text: string) {
    const words = new Map(waiting().get(id)).set(stamp, text);
    useDraftCopies.setState({ waiting: new Map(waiting()).set(id, words) });
  },
  forget(id: string, stamp?: string) {
    const words = waiting().get(id);
    if (!words || (stamp && !words.has(stamp))) return;
    const next = new Map(waiting());
    if (stamp && words.size > 1) {
      const rest = new Map(words);
      rest.delete(stamp);
      next.set(id, rest);
    } else next.delete(id);
    useDraftCopies.setState({ waiting: next });
    return true;
  },
  confirm(id: string, stamp: string, local?: string, saved?: string) {
    if (pendingCopies.forget(id, stamp) && (!local || local === saved)) saveStatus(id, false);
  },
  // A failed readback can hide a successful write. A peer can even dismiss
  // that exact copy before this window is able to read storage again.
  observe(before: Stored, after: Stored, local: Record<string, string>) {
    for (const [id, words] of waiting()) {
      for (const [stamp, text] of words) {
        const known = (state: Stored) =>
          state.cleared?.[id] === stamp ||
          state.inputs?.[id] === "!" + stamp ||
          state.copies?.[id]?.some((item) => item.stamp === stamp && item.text === text);
        if (known(before) || known(after)) pendingCopies.confirm(id, stamp, local[id], after.stamps?.[id]);
      }
    }
    if (before.copies || after.copies) useDraftCopies.setState({ copies: (checkedDrafts() ?? after).copies ?? {} });
  },
  write(id: string, state: Stored, verify = false, input?: Input, current = true) {
    const firstCopy =
      input && !input.saved && !input.copied && state.copies?.[id]?.some((copy) => copy.owner === input.owner);
    const raw = JSON.stringify({ state, version: 0 });
    localStorage.setItem(DRAFT_KEY, raw);
    if ((verify || firstCopy || (current && pendingCopies.has(id))) && localStorage.getItem(DRAFT_KEY) !== raw)
      return false;
    if (firstCopy) input.copied = true;
    if (current) pendingCopies.forget(id);
    return true;
  },
  // Under the draft lock. Leave the winning text, marker and command intact.
  adopt(id: string) {
    if (!pendingCopies.has(id)) return;
    try {
      const state = stored();
      if (!state) return;
      keepPeer(id, state, state);
      if (pendingCopies.write(id, state)) useDraftCopies.setState({ copies: state.copies ?? {} });
    } catch {
      // Keep the warning and all pending selections for the next write.
    }
  },
};

// Only a retry of our own last durable letter, or of a first write that
// left the original untouched. Another window can replace either one.
function retrySelection(id: string, state: Stored, prior: Stored, seen: Base) {
  const retry = seen.retry;
  if (!retry || seen.text !== (prior.text[id] ?? "") || seen.stamp !== prior.stamps?.[id]) return false;
  const { owner, original, displaced } = retry;
  const marker = prior.inputs?.[id];
  const ours = prior.inputOwners?.[id] === owner;
  if (ours && original && marker === "!" + original) return true;
  const current = ours && marker === (original ?? "");
  // The untouched revision can itself be another editor's unfinished letter.
  const untouched = typeof displaced === "object" && seen.stamp === original && seen.text === displaced.text;
  if (!current && !untouched) return false;
  if (!displaced || retry.accepted || (original && prior.cleared?.[id] === original)) {
    releaseInputCopy(id, state, owner, original);
    return true;
  }
  const source =
    displaced === "stored"
      ? prior.copies?.[id]?.find((copy) => copy.owner === owner && copy.stamp === original)
      : displaced;
  if (source) protectSelection(id, state, owner, { text: source.text, stamp: original });
  return true;
}

/** Reading the latest value under a lock does not mean the editor has seen it.
 * Save the displaced text in the same write as the keystroke, never concatenate
 * unseen words with the user's next instruction. */
export function keepPeer(id: string, state: Stored, prior: Stored, base?: Base, seen?: Base, current = true) {
  // Empty local and stored drafts can compare equal even while a selection
  // is waiting. A new composition or a quote must save it too.
  const text = prior.text[id];
  // An older queued edit cannot publish a selection from a later revision.
  const unsaved = current && waiting().get(id);
  if (unsaved) {
    for (const [stamp, words] of unsaved) {
      if (stamp === prior.cleared?.[id] || prior.inputs?.[id] === "!" + stamp) continue;
      if (stamp !== prior.stamps?.[id] && !inserted(words, state.text[id] ?? "")) keepCopy(id, state, words, stamp);
    }
  }
  if (base && seen && retrySelection(id, state, prior, seen)) return;
  if (!base || !text || text === state.text[id]) return;
  const stamp = prior.stamps?.[id];
  if (seen?.accepted && seen.stamp === stamp) return;
  if (!unsaved && base.text === text && base.stamp === stamp) return;
  keepCopy(id, state, text, unsaved ? stamp : undefined);
}

export function keepCopy(id: string, state: Stored, text: string, stamp?: string) {
  const copies = state.copies?.[id] ?? [];
  if (copies.some((item) => item.text === text && (!item.stamp || item.stamp === stamp))) return;
  const copy = { text, owner: crypto.randomUUID(), ...(stamp && { stamp }) };
  state.copies = { ...state.copies, [id]: [...copies, copy] };
}

function removeCopies(id: string, state: Stored, matches: (copy: DraftCopies[string][number]) => boolean) {
  const copies = state.copies?.[id];
  if (!state.copies || !copies?.some(matches)) return false;
  const rest = copies.filter((copy) => !matches(copy));
  state.copies = rest.length ? { ...state.copies, [id]: rest } : without(state.copies, id);
  if (!Object.keys(state.copies).length) delete state.copies;
  return true;
}

export const acceptCopy = (id: string, state: Stored, stamp: string) =>
  removeCopies(id, state, (copy) => copy.stamp === stamp);

export function releaseInputCopy(id: string, state: Stored, owner: string, stamp?: string) {
  return removeCopies(id, state, (copy) => copy.owner === owner && copy.stamp === stamp);
}

// Inserting one contiguous span retains every character, even in the middle.
export function inserted(before: string, after: string) {
  if (after.length < before.length) return false;
  if (after.startsWith(before)) return true;
  if (after.length === before.length) return false;
  let at = 0;
  while (at < before.length && before[at] === after[at]) at++;
  return after.endsWith(before.slice(at));
}

/** A durable replacement was already saved with its original. If that
 * copy disappeared, retain the dismissal, even before the editor closes. */
export function interruptedSelection(before: string, saved: string) {
  return inserted(before, saved) ? { text: before } : ("stored" as const);
}

/** Store a displaced selection and the intermediate letter in one write.
 * The composition's owner also identifies the copy after a forced close. */
export function protectSelection(id: string, state: Stored, owner: string, { text, stamp }: Base, previous = text) {
  const copies = state.copies?.[id];
  const held = copies?.some((copy) => copy.owner === owner && copy.stamp === stamp);
  if (inserted(text, state.text[id] ?? "")) {
    if (held) releaseInputCopy(id, state, owner, stamp);
  } else if (!held && inserted(text, previous)) {
    state.copies = { ...state.copies, [id]: [...(copies ?? []), { text, owner, stamp }] };
  }
}

export function saveStatus(id: string, failed: boolean) {
  failed ||= pendingCopies.has(id);
  const state = useDraftCopies.getState();
  if (!!state.failed[id] !== failed)
    useDraftCopies.setState({ failed: failed ? { ...state.failed, [id]: true } : without(state.failed, id) });
}

/** Stop treating the edit as queued as soon as we enter the lock. A cancelled
 * composition can have the same stamp as the saved draft after a failed write.
 * No later storage event should have to wait for the promise continuation. */
export function saveEdit(
  id: string,
  pending: { order: number },
  save: (order: number) => boolean | undefined,
  current: () => boolean,
) {
  const order = pending.order;
  void writing(() => {
    pending.order = 0;
    return save(order);
  }).then((ok) => {
    pending.order = 0; // A denied lock never called save.
    if (current()) saveStatus(id, !ok);
  });
}

/** If the lock itself is unavailable, the callback never sees a storage error. */
export function finishWriting(id: string, stillHere: () => boolean, change: () => void) {
  void writing(() => {
    change();
    return true;
  }).then((entered) => {
    if (!entered && stillHere()) saveStatus(id, true);
  });
}

export function dismissCopy(id: string, copy: MoveCopy) {
  return writing(() => {
    const state = stored();
    const items = state?.copies?.[id];
    if (!state?.copies || !items?.some((item) => sameMove(item, copy))) return false;
    const rest = items.filter((item) => !sameMove(item, copy));
    if (rest.length) state.copies[id] = rest;
    else delete state.copies[id];
    if (!Object.keys(state.copies).length) delete state.copies;
    try {
      localStorage.setItem(DRAFT_KEY, JSON.stringify({ state, version: 0 }));
      const stamp = items.find((item) => sameMove(item, copy))?.stamp;
      if (stamp) pendingCopies.forget(id, stamp);
      useDraftCopies.setState({ copies: state.copies ?? {} });
      return true;
    } catch {
      return false;
    }
  });
}
