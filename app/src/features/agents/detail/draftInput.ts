import { DRAFT_KEY, parsed, type Stored } from "./draftStorage";
import { draftSaved } from "./writing";

export type Input = { text: string; stamp?: string; editor?: boolean; saved?: boolean; cleared?: string };
export type Syllable = Input & { previous: Input };

// The editor can receive an acknowledgement even before its first input event.
export const activeEditors = new Map<string, Input>();

/** Reconcile the final syllable, never its intermediate symbols. Another
 * window can consume the last stored letter before compositionend, or
 * a new syllable can start before a previous edit gets the writing lock. */
export function ending(input: Input, now: Input, peer: Input, seen?: string) {
  const { text } = now;
  if (now.stamp && (input.cleared === now.stamp || peer.cleared === now.stamp)) return { adopt: true };
  // The storage event may have arrived during composition. Equal final
  // letters must share the version and command mark that actually won.
  if (text === peer.text && now.stamp !== peer.stamp) return { adopt: true };
  if (seen && peer.text.startsWith(seen + "\n") && text !== seen && text !== peer.text)
    return { append: text + peer.text.slice(seen.length) };
  const cancelled = input.saved && now.stamp === input.stamp && peer.stamp !== input.stamp && text === input.text;
  if (cancelled || (text === seen && !peer.text) || (text && peer.text.startsWith(text + "\n"))) return { adopt: true };
  return { commit: !!text && text !== peer.text && (text !== input.text || !input.saved) };
}

function save(state: Stored) {
  const value = JSON.stringify({ state, version: 0 });
  localStorage.setItem(DRAFT_KEY, value);
  return localStorage.getItem(DRAFT_KEY) === value;
}

function removeText(state: Stored, id: string) {
  delete state.text[id];
  delete state.marks[id];
  if (state.stamps) delete state.stamps[id];
}

/** Under the draft lock. Keep unconfirmed letters, even in a different
 * window, but never restore the sent revision if composition is cancelled. */
export function acknowledgeInput(id: string, stamp?: string): boolean | undefined {
  if (!stamp) return;
  try {
    const state = parsed(localStorage.getItem(DRAFT_KEY));
    if (!state) return;
    const original = state.inputs?.[id];
    if (
      original !== stamp &&
      original !== "!" + stamp &&
      !(activeEditors.get(id)?.stamp === stamp && state.stamps?.[id] === stamp)
    )
      return;
    if (state.stamps?.[id] === stamp) {
      state.cleared = { ...state.cleared, [id]: stamp };
      removeText(state, id);
    }
    state.inputs = { ...state.inputs, [id]: "!" + stamp };
    return save(state);
  } catch {
    return false;
  }
}

export function acceptedBeforeInput(id: string, prior: Stored | undefined, input: Syllable) {
  return input.editor && input.saved && input.stamp && input.previous.stamp === input.stamp && !prior?.text[id];
}

export function recordInput(state: Stored, id: string, input?: Syllable, cleared = false, before?: string) {
  if (input?.editor) {
    // An editor can start out empty. A peer may consume the new revision
    // before the original window finishes composing its first syllable.
    const stamp = input.stamp ?? "";
    const sent = stamp && (cleared || state.inputs?.[id] === "!" + stamp);
    state.inputs = { ...state.inputs, [id]: sent ? "!" + stamp : stamp };
    if (sent && state.stamps?.[id] === stamp) removeText(state, id);
  } else if (state.inputs) {
    if (before && !state.text[id] && state.inputs[id] !== undefined) state.cleared = { ...state.cleared, [id]: before };
    delete state.inputs[id];
    if (!Object.keys(state.inputs).length) delete state.inputs;
  }
}

/** Clear only the marker for this composition. The committed text is already durable. */
export function finishInput(id: string, initial: Input) {
  try {
    const raw = localStorage.getItem(DRAFT_KEY);
    const state = parsed(raw);
    const stamp = initial.stamp ?? "";
    if (state?.inputs && [stamp, "!" + stamp].includes(state.inputs[id] ?? "?")) {
      recordInput(state, id);
      if (save(state)) draftSaved(id);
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
