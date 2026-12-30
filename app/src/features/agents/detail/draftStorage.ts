export const DRAFT_KEY = "devbox.agentDrafts";

import type { MutationAttempt } from "../../../rpc/mutationAttempt";
import { stringMap } from "./storage";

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

export interface Drafts {
  text: Record<string, string>;
  marks: Record<string, Mark>;
  /** The CLI may have received this exact draft. One number per current draft, never a cache. */
  cliAttempts?: Record<string, string>;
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
export type Edits = Record<string, QueueEditing>;
export type Alternatives = Record<string, QueueEditing[]>;
export interface MoveCopy {
  text: string;
  owner: string;
}
export type Moves = Record<string, MoveCopy>;
/** A cancelled selection can still receive an answer for its original revision. */
export type DraftCopies = Record<string, (MoveCopy & { stamp?: string })[]>;
type InputParents = Record<string, { marker: string; owner: string; stamp: string }[]>;

/** What is written and not sent, as it is stored. */
export interface Stored extends Drafts {
  /** Only for looking up an existing CLI attempt. Absence is never permission to reissue it. */
  cliReceipts?: Record<string, MutationAttempt>;
  /** Which revision an unfinished syllable may revert to. */
  inputs?: Record<string, string>;
  /** The composition that wrote each marker. Absent on older drafts. */
  inputOwners?: Record<string, string>;
  /** Only while an editor is composing on another editor's unfinished letter. */
  inputParents?: InputParents;
  /** Last consumed stamp, including between syllables and before its storage event. */
  cleared?: Record<string, string>;
  /** Shared across windows. Unlike the in-memory counter, this survives a reload. */
  stamps?: Record<string, string>;
  /** Reservations the daemon may have withdrawn while moving the task. */
  moves?: Moves;
  /** Different texts that were still in flight in other editors. Never submitted automatically. */
  copies?: DraftCopies;
  /** One for each task, once there was one. */
  edits?: Edits;
  /** A saved conflict can itself be edited concurrently after reopening both windows. */
  alternatives?: Alternatives;
}

function moveMap(value: unknown): Moves {
  const moves: Moves = {};
  for (const [id, copy] of Object.entries((value ?? {}) as Record<string, Partial<MoveCopy> | string | null>)) {
    if (typeof copy === "string") moves[id] = { text: copy, owner: "" };
    else if (typeof copy?.text === "string" && typeof copy.owner === "string")
      moves[id] = { text: copy.text, owner: copy.owner };
  }
  return moves;
}

function copiesIn(value: unknown): DraftCopies | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return;
  const copies: DraftCopies = {};
  for (const [id, items] of Object.entries(value)) {
    if (!Array.isArray(items)) continue;
    const valid = items.filter((item) => typeof item?.text === "string" && typeof item?.owner === "string");
    if (valid.length) copies[id] = valid;
  }
  return Object.keys(copies).length ? copies : undefined;
}

function parentsIn(state: Partial<Stored>) {
  const value = state.inputParents;
  if (!value || typeof value !== "object" || Array.isArray(value)) return;
  const parents: InputParents = {};
  for (const [id, rows] of Object.entries(value)) {
    if (!Array.isArray(rows) || !rows.length) continue;
    if (typeof state.inputs?.[id] !== "string" || !state.inputOwners?.[id]) continue;
    const valid = rows.every(
      (row) => typeof row?.marker === "string" && typeof row.owner === "string" && typeof row.stamp === "string",
    );
    if (valid) parents[id] = rows.map(({ marker, owner, stamp }) => ({ marker, owner, stamp }));
  }
  return Object.keys(parents).length ? parents : undefined;
}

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
function otherEditsIn(value: unknown): Alternatives {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  const result: Alternatives = {};
  for (const [id, item] of Object.entries(value)) {
    // Older drafts allowed only one alternative.
    const edits = Object.values(editMap(Array.isArray(item) ? item : [item]));
    if (edits.length) result[id] = edits;
  }
  return result;
}
/** Missing on older installs. A damaged attempt marker is not proof that the draft was never submitted. */
function attemptMap(value: unknown, stamps: Record<string, string>): Record<string, string> {
  if (value === undefined) return {};
  if (!value || typeof value !== "object" || Array.isArray(value)) return { ...stamps };
  const attempts = stringMap(value);
  for (const id of Object.keys(value)) {
    const stamp = stamps[id];
    if (!attempts[id] && stamp) attempts[id] = stamp;
  }
  return attempts;
}

/** Drafts stored before commands were marked have no `marks`. */
export function draftsIn(state: unknown) {
  const { text, marks, stamps, moves, alternatives, cliAttempts, cliReceipts } = (state ?? {}) as Partial<Stored>;
  const versions = stringMap(stamps);
  const attempted = attemptMap(cliAttempts, versions);
  // Either half of a partially recovered receipt is reason to hold the draft.
  if (cliReceipts) {
    for (const [id, stamp] of Object.entries(versions))
      if (!attempted[id] && cliReceipts[id]?.requestId === stamp) attempted[id] = stamp;
  }
  return {
    text: stringMap(text),
    marks: markMap(marks),
    stamps: versions,
    cliAttempts: attempted,
    moves: moveMap(moves),
    alternatives: otherEditsIn(alternatives),
  };
}
function receiptsIn(value: unknown, attempts: Record<string, string>) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return;
  const receipts: Record<string, MutationAttempt> = {};
  for (const [task, requestId] of Object.entries(attempts)) {
    const receipt = (value as Record<string, MutationAttempt | undefined>)[task];
    if (
      receipt?.requestId !== requestId ||
      typeof receipt.daemonId !== "string" ||
      !Number.isSafeInteger(receipt.sentAt)
    )
      continue;
    receipts[task] = { requestId, daemonId: receipt.daemonId, sentAt: receipt.sentAt };
  }
  return Object.keys(receipts).length ? receipts : undefined;
}
export function parsed(raw: string | null): Stored | undefined {
  try {
    if (raw === null) return undefined;
    const state = (JSON.parse(raw) as { state?: Partial<Stored> | null } | null)?.state;
    const drafts = draftsIn(state);
    return {
      ...drafts,
      cliReceipts: receiptsIn(state?.cliReceipts, drafts.cliAttempts),
      copies: copiesIn(state?.copies),
      cleared: state?.cleared ? stringMap(state.cleared) : undefined,
      inputs: state?.inputs ? stringMap(state.inputs) : undefined,
      inputOwners: state?.inputOwners ? stringMap(state.inputOwners) : undefined,
      inputParents: state?.inputParents ? parentsIn(state) : undefined,
      edits: state?.edits ? editMap(state.edits) : undefined,
    };
  } catch {
    return undefined;
  }
}

export const sameMove = (a?: MoveCopy, b?: MoveCopy) => !!a && !!b && a.owner === b.owner && a.text === b.text;

/** What is behind `/name` at the start of a text, "" if nothing is. Nothing if the text starts with another word. */
export function behindName(text: string, name: string): string | undefined {
  const rest = text.startsWith(`/${name}`) ? text.slice(name.length + 1) : undefined;
  return rest && !/^\s/.test(rest) ? undefined : rest;
}
/** The first word, or the whole name the text is `marked` with: a name can have spaces in it. */
export const firstWord = (text: string, marked?: string): string =>
  marked !== undefined && behindName(text, marked) !== undefined ? `/${marked}` : (/^\S*/.exec(text)?.[0] ?? "");
export const sameMark = (a?: Mark, b?: Mark) => a?.name === b?.name && a?.origin === b?.origin && !a?.late === !b?.late;

/** A saved peer edit can start with every word of the pending instruction.
 * Only an extension of this exact local revision can be trimmed on receipt.
 * Read its command from the same snapshot as the words being extended. */
export function editBase(id: string, text: string, local: Stored, saved?: Stored, editingHere: boolean = false) {
  const same = !!saved && local.stamps?.[id] === saved.stamps?.[id] && local.text[id] === saved.text[id];
  // Choose the same source as checkedDraft, including an unfinished syllable.
  // A command attached to another branch cannot make this window's text executable.
  const before = !saved || same || editingHere ? local : saved;
  const mark = before.marks[id];
  const keeps = firstWord(text, mark?.name) === firstWord(before.text[id] ?? "", mark?.name);
  return { mark: keeps ? mark : undefined, added: same };
}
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
export function markOf(text: string, stored: Mark | undefined): Mark {
  if (!text.startsWith("/")) return { origin: "typed" };
  const { name, origin, late } = stored ?? { origin: "outside" };
  return name !== undefined && behindName(text, name) !== undefined ? { name, origin, late } : { origin };
}

export function without<T>(all: Record<string, T>, id: string): Record<string, T> {
  const { [id]: _, ...others } = all;
  return others;
}
export const withMark = (marks: Record<string, Mark>, id: string, mark: Mark | undefined) =>
  mark ? { ...marks, [id]: mark } : without(marks, id);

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

export interface Draft {
  text: string;
  /** The name it is marked with. */
  command?: string;
  origin: Mark["origin"];
  late?: boolean;
  /** Another one after each change, wherever it came from. */
  version: number;
}

/** Nothing if the storage holds nothing that can be read. */
export function stored(missing?: Stored): Stored | undefined {
  try {
    const raw = localStorage.getItem(DRAFT_KEY);
    return raw === null ? missing : parsed(raw);
  } catch {
    return undefined;
  }
}
/** Only a successful read can tell a new profile from an unavailable store. */
export const checkedDrafts = () => stored({ text: {}, marks: {} });
/** An empty draft is no entry: it would stay for good, of each task there ever was. */
export function filled<T>(all: Record<string, T>, text: Record<string, string>): Record<string, T> {
  return Object.fromEntries(Object.entries(all).filter(([id]) => text[id]));
}

/** Update the version the window actually saw. A second editor may already
 * have written a replacement while this change was waiting for the lock. */
export function editedState(task: string, saved?: Stored, edit?: QueueEditing, before?: QueueEditing) {
  const { edits = {}, alternatives = {}, ...others } = saved ?? { text: {}, marks: {} };
  const primary = edits[task];
  const versions = [...(primary ? [primary] : []), ...(alternatives[task] ?? [])];
  const index = versions.findIndex((row) => sameEdit(row, before));
  // A delayed close is never permission to drop a replacement. A delayed
  // keystroke starts a separate branch only if it really changed a row.
  if (index < 0 && (!edit || (primary && before?.instruction !== edit.instruction))) return;
  if (index >= 0) versions.splice(index, 1);
  if (edit && !versions.some((row) => sameEdit(row, edit)))
    versions.splice(index < 0 ? versions.length : index, 0, edit);
  if (versions[0]) edits[task] = versions[0];
  else delete edits[task];
  if (versions.length > 1) alternatives[task] = versions.slice(1);
  else delete alternatives[task];
  return { ...others, edits, alternatives };
}
