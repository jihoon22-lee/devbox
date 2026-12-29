import { create } from "zustand";
import { DRAFT_KEY, type DraftCopies, type MoveCopy, type Stored, sameMove, stored, without } from "./draftStorage";
import { writing } from "./writing";

export type Base = {
  text: string;
  stamp?: string;
  /** Local edits can advance several times before a successful write replaces this snapshot. */
  retry?: { owner: string; original?: string };
};
export const useDraftCopies = create<{ copies: DraftCopies; failed: Record<string, boolean> }>(() => ({
  copies: stored()?.copies ?? {},
  failed: {},
}));

/** Reading the latest value under a lock does not mean the editor has seen it.
 * Save the displaced text in the same write as the keystroke, never concatenate
 * unseen words with the user's next instruction. */
export function keepPeer(id: string, state: Stored, prior: Stored, base?: Base, seen?: Base) {
  const retry = seen?.retry;
  if (
    base &&
    retry &&
    seen &&
    seen.text === (prior.text[id] ?? "") &&
    seen.stamp === prior.stamps?.[id] &&
    prior.inputOwners?.[id] === retry.owner &&
    prior.inputs?.[id] === (retry.original ?? "") &&
    releaseInputCopy(id, state, retry.owner, retry.original)
  )
    return;
  const text = prior.text[id];
  if (!base || !text || text === state.text[id]) return;
  if (base.text === text && base.stamp === prior.stamps?.[id]) return;
  keepCopy(id, state, text);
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
function inserted(before: string, after: string) {
  if (after.length < before.length) return false;
  if (after.startsWith(before)) return true;
  if (after.length === before.length) return false;
  let at = 0;
  while (at < before.length && before[at] === after[at]) at++;
  return after.endsWith(before.slice(at));
}

/** Store a displaced selection and the intermediate letter in one write.
 * The composition's owner also identifies the copy after a forced close. */
export function protectSelection(id: string, state: Stored, owner: string, { text, stamp }: Base) {
  const copies = state.copies?.[id];
  const held = copies?.some((copy) => copy.owner === owner && copy.stamp === stamp);
  if (inserted(text, state.text[id] ?? "")) {
    if (held) releaseInputCopy(id, state, owner, stamp);
  } else if (!held) {
    state.copies = { ...state.copies, [id]: [...(copies ?? []), { text, owner, stamp }] };
  }
}

export function saveStatus(id: string, failed: boolean) {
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
      useDraftCopies.setState({ copies: state.copies ?? {} });
      return true;
    } catch {
      return false;
    }
  });
}
