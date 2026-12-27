import { DRAFT_KEY, parsed, type Stored } from "./draftStorage";

export type Input = { text: string; stamp?: string; editor?: boolean; saved?: boolean };
export type Syllable = Input & { previous: Input };

// The editor can receive an acknowledgement even before its first input event.
export const activeEditors = new Map<string, Input>();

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
    if (state.stamps?.[id] === stamp) removeText(state, id);
    state.inputs = { ...state.inputs, [id]: "!" + stamp };
    return save(state);
  } catch {
    return false;
  }
}

export function acceptedBeforeInput(id: string, prior: Stored | undefined, input: Syllable) {
  return input.editor && input.saved && input.stamp && input.previous.stamp === input.stamp && !prior?.text[id];
}

export function recordInput(state: Stored, id: string, input?: Syllable, cleared = false) {
  if (input?.editor && input.stamp) {
    const sent = cleared || state.inputs?.[id] === "!" + input.stamp;
    state.inputs = { ...state.inputs, [id]: sent ? "!" + input.stamp : input.stamp };
    if (sent && state.stamps?.[id] === input.stamp) removeText(state, id);
  } else if (state.inputs) {
    delete state.inputs[id];
    if (!Object.keys(state.inputs).length) delete state.inputs;
  }
}

/** Clear only the marker for this composition. The committed text is already durable. */
export function finishInput(id: string, initial: Input) {
  try {
    const state = parsed(localStorage.getItem(DRAFT_KEY));
    if (initial.stamp && state?.inputs && [initial.stamp, "!" + initial.stamp].includes(state.inputs[id] ?? "")) {
      recordInput(state, id);
      save(state);
    }
    return state;
  } catch {
    return;
  }
}
