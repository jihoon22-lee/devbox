import {
  acceptCopy,
  type Base,
  inserted,
  interruptedSelection,
  keepCopy,
  pendingCopies,
  protectSelection,
  releaseInputCopy,
  useDraftCopies,
} from "./draftCopies";
import { DRAFT_KEY, parsed, type Stored } from "./draftStorage";
import { draftSaved } from "./writing";

export type Input = {
  text: string;
  stamp?: string;
  editor?: boolean;
  saved?: boolean;
  copied?: boolean;
  interrupted?: boolean;
  dropped?: boolean;
  cleared?: string;
  accepted?: boolean;
  superseded?: boolean;
  owner?: string;
};
export type Syllable = { initial: Input; previous: Input };

// The editor can receive an acknowledgement even before its first input event.
export const activeEditors = new Map<string, Input>();

// A mounted editor can write back synchronously while its task is removed.
export function dropInput(id: string) {
  const input = activeEditors.get(id);
  if (input) input.dropped = true;
  activeEditors.delete(id);
  pendingCopies.forget(id);
}

// Two editors can start from the same revision. Keep the identity of the
// composition that wrote the marker, even if its lock was granted late.
function ownInput(state: Stored, id: string, input: Input) {
  input.owner ??= crypto.randomUUID();
  state.inputOwners = { ...state.inputOwners, [id]: input.owner };
  return input.owner;
}

/** Reconcile the final syllable, never its intermediate symbols. Another
 * window can consume the last stored letter before compositionend, or
 * a new syllable can start before a previous edit gets the writing lock. */
export function ending(input: Input, now: Input, peer: Input, seen?: string) {
  const { text } = now;
  if (input.superseded) return { adopt: true };
  if (now.stamp && (input.cleared === now.stamp || peer.cleared === now.stamp)) return { adopt: true };
  if (input.accepted && now.stamp === input.stamp) return { adopt: true };
  // The storage event may have arrived during composition. Equal final
  // letters must share the version and command mark that actually won.
  if (text === peer.text && now.stamp !== peer.stamp) return { adopt: true };
  if (seen && peer.text.startsWith(seen + "\n") && text !== seen && text !== peer.text)
    return { append: text + peer.text.slice(seen.length) };
  const cancelled = input.saved && now.stamp === input.stamp && peer.stamp !== input.stamp && text === input.text;
  if (cancelled || (text === seen && !peer.text) || (text && peer.text.startsWith(text + "\n"))) return { adopt: true };
  if (!text && input.text && input.text === peer.text && input.stamp === peer.stamp) return { commit: true };
  return { commit: !!text && text !== peer.text && (text !== input.text || !input.saved) };
}

function save(state: Stored, copiesChanged = false) {
  const value = JSON.stringify({ state, version: 0 });
  localStorage.setItem(DRAFT_KEY, value);
  if (localStorage.getItem(DRAFT_KEY) !== value) return false;
  if (copiesChanged) useDraftCopies.setState({ copies: state.copies ?? {} });
  return true;
}

function removeText(state: Stored, id: string) {
  delete state.text[id];
  delete state.marks[id];
  if (state.stamps) delete state.stamps[id];
}

/** Under the draft lock. Keep unconfirmed letters, even in a different
 * window, but never restore the sent revision if composition is cancelled. */
export function acknowledgeInput(id: string, stamp?: string, seen?: Base, local?: string): boolean | undefined {
  if (!stamp) return;
  try {
    const active = activeEditors.get(id);
    if (active?.stamp === stamp) active.accepted = true;
    pendingCopies.confirm(id, stamp, local, seen?.stamp);
    if (seen?.stamp === stamp && local !== stamp && useDraftCopies.getState().failed[id]) seen.accepted = true;
    const retry = seen?.retry?.original === stamp ? seen.retry : undefined;
    if (retry) retry.accepted = true;
    const state = parsed(localStorage.getItem(DRAFT_KEY));
    if (!state) return;
    const original = state.inputs?.[id];
    const current = state.stamps?.[id] === stamp;
    const marked = original === stamp || original === "!" + stamp;
    // A peer may learn the outcome while a nested composition has even
    // removed the last letter. Only mark the revision that was accepted.
    const parents = state.inputParents?.[id];
    let nested = false;
    if (parents) {
      for (const parent of parents) {
        if (parent.marker !== stamp && parent.marker !== "!" + stamp) continue;
        parent.marker = "!" + stamp;
        nested = true;
      }
    }
    const retired = acceptCopy(id, state, stamp);
    if (!marked && !nested && !(current && active?.stamp === stamp)) {
      // If even the first replacement failed, there is no marker to settle.
      // Only the stored original was sent. Keep the newer local letter.
      if (current && seen?.stamp === stamp && (retry?.displaced || seen.accepted) && seen.text === state.text[id]) {
        removeText(state, id);
        state.cleared = { ...state.cleared, [id]: stamp };
        return save(state, retired);
      }
      if (!retired) return;
      if (!save(state, true)) return false;
      return current ? undefined : true;
    }
    if (original === undefined && active) ownInput(state, id, active);
    if (marked || original === undefined) state.inputs = { ...state.inputs, [id]: "!" + stamp };
    if (current || parents?.at(-1)?.stamp === stamp) state.cleared = { ...state.cleared, [id]: stamp };
    if (current) removeText(state, id);
    return save(state, retired);
  } catch {
    return false;
  }
}

export function acceptedBeforeInput(id: string, prior: Stored | undefined, { initial, previous }: Syllable) {
  return initial.editor && initial.saved && initial.stamp && previous.stamp === initial.stamp && !prior?.text[id];
}

function accepted(state: Stored, id: string, input: Input) {
  const stamp = input.stamp;
  return stamp && (input.accepted || state.cleared?.[id] === stamp || state.inputs?.[id] === "!" + stamp);
}

function clearParents(state: Stored, id: string) {
  if (!state.inputParents) return;
  delete state.inputParents[id];
  if (!Object.keys(state.inputParents).length) delete state.inputParents;
}

// A new editor can start on an unfinished revision. Keep only the markers
// it can roll back to, never the text. A returning editor resumes its entry.
function nest(state: Stored, id: string, input: Input, before?: string) {
  const owner = state.inputOwners?.[id];
  const marker = state.inputs?.[id];
  if (!owner || owner === input.owner || marker === undefined) return;
  const parents = state.inputParents?.[id] ?? [];
  const index = parents.findIndex((parent) => parent.owner === input.owner);
  if (index >= 0) {
    if (parents[index]?.marker === "!" + input.stamp) input.accepted = true;
    parents.splice(index);
    if (!parents.length) clearParents(state, id);
  } else if (before === input.stamp) {
    // Another editor may already have reverted to the very same revision.
    // Keep any real parent behind it, without nesting this revision twice.
    const stamp = before ?? "";
    if (marker === stamp || marker === "!" + stamp) return;
    parents.push({ owner, marker, stamp });
    state.inputParents = { ...state.inputParents, [id]: parents };
  } else clearParents(state, id);
}

export function recordInput(
  state: Stored,
  id: string,
  input?: Input,
  cleared = false,
  prior?: Stored,
  revert?: string,
) {
  const before = prior?.stamps?.[id];
  if (input?.editor) {
    // An editor can start out empty. A peer may consume the new revision
    // before the original window finishes composing its first syllable.
    nest(state, id, input, before);
    const stamp = input.stamp ?? "";
    const sent = stamp && (cleared || accepted(state, id, input));
    if (sent) input.accepted = true;
    state.inputs = { ...state.inputs, [id]: sent ? "!" + stamp : stamp };
    const first = !input.owner || prior?.inputOwners?.[id] !== input.owner;
    const owner = ownInput(state, id, input);
    if (input.text && !sent) {
      const starts = before === input.stamp && prior?.text[id] === input.text;
      const continues = prior?.inputOwners?.[id] === owner && prior?.inputs?.[id] === stamp;
      if (starts || continues) protectSelection(id, state, owner, input, prior?.text[id] ?? "");
      // Erasing a local selection can temporarily match an empty store.
      else if (first && !input.saved) protectSelection(id, state, owner, input);
    }
    if (sent && state.stamps?.[id] === stamp) removeText(state, id);
  } else if (state.inputs) {
    const owner = state.inputOwners?.[id];
    if (revert !== undefined && owner) releaseInputCopy(id, state, owner, revert || undefined);
    const parents = state.inputParents?.[id];
    const parent = parents?.at(-1);
    if (parent && state.inputOwners && parent.stamp === revert && (state.stamps?.[id] ?? "") === revert) {
      state.inputs[id] = parent.marker;
      state.inputOwners[id] = parent.owner;
      parents?.pop();
      if (!parents?.length) clearParents(state, id);
      return;
    }
    clearParents(state, id);
    if (before && !state.text[id] && state.inputs[id] !== undefined) state.cleared = { ...state.cleared, [id]: before };
    delete state.inputs[id];
    if (!Object.keys(state.inputs).length) delete state.inputs;
    if (state.inputOwners) {
      delete state.inputOwners[id];
      if (!Object.keys(state.inputOwners).length) delete state.inputOwners;
    }
  }
}

// The next successful write can be a fresh edit or an appended quote.
// Keep the displaced words only until that write replaces the snapshot.
function retryWrite(seen: Base, initial: Input, interrupted: boolean) {
  const owner = initial.owner ?? crypto.randomUUID();
  const displaced = interrupted ? interruptedSelection(initial.text, seen.text) : undefined;
  seen.retry = { owner, original: initial.stamp, displaced };
  return { retry: interrupted ? { base: initial } : { revert: initial.stamp ?? "" } };
}

function localSelection(initial: Input, seen?: Base) {
  return (
    initial.text &&
    initial.stamp &&
    !initial.saved &&
    !initial.copied &&
    seen?.stamp !== initial.stamp &&
    seen?.retry?.original !== initial.stamp
  );
}

// Closing the editor gives up its last reference to the selected words.
// Neither the writing lock nor even a read of storage is guaranteed.
export function releaseEditor(id: string, initial: Input, now: Input, seen?: Base) {
  if (activeEditors.get(id) !== initial) return false;
  activeEditors.delete(id);
  if (
    initial.interrupted &&
    !initial.accepted &&
    initial.stamp &&
    localSelection(initial, seen) &&
    !inserted(initial.text, now.text)
  )
    pendingCopies.remember(id, initial.stamp, initial.text);
  return true;
}

/** Finish under the draft lock. A failed cancellation can leave our own
 * intermediate letter in storage. Never mistake a peer's edit for it. */
export function finishInput(id: string, initial: Input, now: Input, seen?: Base) {
  try {
    const raw = localStorage.getItem(DRAFT_KEY);
    const state = parsed(raw);
    const stamp = initial.stamp ?? "";
    // On an older draft the first cancellation assigns its first UUID.
    const cancelled = now.text === initial.text && (!initial.stamp || now.stamp === initial.stamp);
    const sent = initial.accepted || (state && accepted(state, id, initial));
    const interrupted = !!initial.interrupted && !cancelled && !sent;
    // The first readback may have failed after the copy reached storage.
    const copied =
      interrupted &&
      pendingCopies.has(id) &&
      state?.copies?.[id]?.some(
        (copy) => copy.owner === initial.owner && copy.stamp === stamp && copy.text === initial.text,
      );
    if (stamp && (sent || copied)) pendingCopies.confirm(id, stamp, now.stamp, state?.stamps?.[id]);
    // The same task can stay open without the editor. Reveal its durable
    // copy even if the last letter still needs a retry under this lock.
    if (
      interrupted &&
      state &&
      (copied || useDraftCopies.getState().copies[id]?.some((copy) => copy.owner === initial.owner))
    )
      useDraftCopies.setState({ copies: state.copies ?? {} });
    // The cancelled selection can still be on screen after a failed
    // restore. A second interrupted replacement still needs that copy.
    const pending = seen?.retry;
    if (
      interrupted &&
      pending &&
      (!pending.original || pending.original === initial.stamp) &&
      state?.copies?.[id]?.some(
        (copy) => copy.owner === pending.owner && copy.stamp === pending.original && copy.text === initial.text,
      )
    )
      pending.displaced = "stored";
    else if (
      interrupted &&
      localSelection(initial, seen) &&
      (!initial.owner || state?.inputOwners?.[id] !== initial.owner)
    )
      return { retry: { base: initial } };
    if (
      interrupted &&
      initial.text &&
      seen &&
      state &&
      seen.text === initial.text &&
      seen.stamp === initial.stamp &&
      state.text[id] === initial.text &&
      state.stamps?.[id] === initial.stamp
    )
      return retryWrite(seen, initial, true);
    const parents = state?.inputParents?.[id];
    if (state && parents && initial.owner) {
      const index = parents.findIndex((parent) => parent.owner === initial.owner);
      const parent = parents[index];
      if (parent) {
        const previous = state.copies?.[id];
        // A nested editor now owns the draft. A cancelled selection may
        // exist in neither the intermediate letter nor the next edit.
        if (
          cancelled &&
          initial.text &&
          parent.marker === stamp &&
          !accepted(state, id, initial) &&
          initial.cleared !== stamp &&
          seen &&
          (seen.stamp ?? "") === parent.stamp &&
          !(seen.text.includes(initial.text) && state.text[id]?.includes(initial.text))
        )
          keepCopy(id, state, initial.text, initial.stamp);
        else if (!interrupted) releaseInputCopy(id, state, initial.owner, initial.stamp);
        initial.superseded = cancelled || (parent.stamp === (now.stamp ?? "") && seen?.text === now.text);
        parents.splice(0, index + 1);
        if (!parents.length) clearParents(state, id);
        if (!save(state, !!previous || !!state.copies?.[id])) return;
        return state;
      }
    }
    const owner = initial.owner === state?.inputOwners?.[id] ? initial.owner : undefined;
    if (owner && state?.inputs && [stamp, "!" + stamp].includes(state.inputs[id] ?? "?")) {
      const intermediate = seen && seen.text !== now.text && seen.text === (state.text[id] ?? "");
      if (intermediate && seen && seen.stamp === state.stamps?.[id]) {
        if (!cancelled || !accepted(state, id, initial)) return retryWrite(seen, initial, interrupted);
        removeText(state, id);
      }
      const revert = cancelled && !accepted(state, id, initial) ? stamp : undefined;
      const released = !interrupted && releaseInputCopy(id, state, owner, initial.stamp);
      recordInput(state, id, undefined, false, undefined, revert);
      if (save(state, released)) draftSaved(id);
    } else if ((raw === null || state) && state?.inputs?.[id] === undefined && !activeEditors.has(id)) {
      // Cancelling before the first edit leaves no marker. A quote with a
      // note can have a recovery copy even before the draft key exists.
      draftSaved(id);
    }
    return state;
  } catch {
    return;
  }
}
