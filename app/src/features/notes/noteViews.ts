import { create } from "zustand";
import type { DocKey } from "../../rpc/gen/rpc";
import { movedKey } from "../documents/effects";
import type { Doc } from "../documents/machine";
import { useDocuments } from "../documents/store";
import { noteKey, VAULT } from "./notePaths";

export type NoteMode = "edit" | "source" | "read";
export const NOTE_MODES: readonly NoteMode[] = ["edit", "source", "read"];

export interface NoteViews {
  /** By path, in the memory of this window. */
  modes: Record<string, NoteMode>;
  /** By document ID: its edit view threw. Until its session ends it is shown as the source. */
  failed: Record<string, true>;
  /** What the next note opens with. */
  last: NoteMode;
  wide: boolean;
  choose(path: string, mode: NoteMode): void;
  /** Writes down the view a note is first shown in; one that has a view keeps it. `toWrite`: a note just made, never read first. */
  settle(path: string, toWrite?: boolean): void;
  fail(docId: string): void;
  setWide(wide: boolean): void;
}

const KEY = "devbox.notes.view";
interface Saved {
  last: NoteMode;
  wide: boolean;
}

/** `null` for a version that is not known: a newer app wrote it, so it is neither read nor written over. */
function read(): Partial<Saved> | null {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (stored === null || typeof stored !== "object" || Array.isArray(stored)) return {};
    const { version, mode, wide } = stored as Record<string, unknown>;
    if (version !== 1) return null;
    return {
      ...(NOTE_MODES.includes(mode as NoteMode) ? { last: mode as NoteMode } : {}),
      ...(typeof wide === "boolean" ? { wide } : {}),
    };
  } catch {
    return {};
  }
}

/** One value at a time, so that what another window wrote of the other one stays. */
function write(change: Partial<Saved>, now: Saved): void {
  const stored = read();
  if (!stored) return;
  const { last, wide } = { ...now, ...stored, ...change };
  try {
    localStorage.setItem(KEY, JSON.stringify({ version: 1, mode: last, wide }));
  } catch {
    // The choice holds for this window.
  }
}

/** Whether the text of the note is there: a document just made has none yet. */
export const textArrived = (doc: Doc | undefined): boolean =>
  !!doc && doc.state !== "Loading" && doc.state !== "Closed";

/** The notes just made that no editor has shown yet, by path. */
const made = new Set<string>();
/** Whether the note was just made, and so its cursor goes to its end. Only the first who asks is told so. */
export const takeMade = (path: string): boolean => made.delete(path);

export const useNoteViews = create<NoteViews>()((set, get) => ({
  modes: {},
  failed: {},
  last: "edit",
  wide: false,
  ...read(),
  choose(path, mode) {
    set(({ modes }) => ({ modes: { ...modes, [path]: mode }, last: mode }));
    write({ last: mode }, get());
  },
  settle(path, toWrite = false) {
    const { modes } = get();
    if (toWrite) made.add(path);
    const now = chosenView(get(), path);
    const mode = toWrite && now === "read" ? "edit" : now;
    if (modes[path] !== mode) set({ modes: { ...modes, [path]: mode } });
  },
  fail(docId) {
    set(({ failed }) => ({ failed: { ...failed, [docId]: true } }));
  },
  setWide(wide) {
    set({ wide });
    write({ wide }, get());
  },
}));

/** The view chosen for a note, or the one it would open with. */
export const chosenView = ({ modes, last }: NoteViews, path: string): NoteMode => modes[path] ?? last;

const openHere = (path: string) => !!useDocuments.getState().find(noteKey(path));

function carry(moves: readonly (readonly [string, string])[]): void {
  const { modes } = useNoteViews.getState();
  const next = { ...modes };
  for (const [from] of moves) delete next[from];
  for (const [from, to] of moves) if (modes[from]) next[to] = modes[from];
  useNoteViews.setState({ modes: next });
}

/** What the daemon renamed. An open note is left to its document, which takes its new path at another moment. */
export function moveNoteViews(from: DocKey, to: DocKey): void {
  if (from.root !== VAULT || to.root !== VAULT) return;
  const moves = Object.keys(useNoteViews.getState().modes).flatMap((path) => {
    const next = movedKey(noteKey(path), from, to)?.path;
    return next === undefined || next === path || openHere(path) ? [] : [[path, next] as const];
  });
  if (moves.length) carry(moves);
}

useDocuments.subscribe(({ docs }, before) => {
  if (docs === before.docs) return;
  const { modes, failed } = useNoteViews.getState();
  const moves: [string, string][] = [];
  for (const [id, { key }] of Object.entries(before.docs)) {
    const now = docs[id]?.key;
    if (now && now !== key && key.root === VAULT && now.root === VAULT && now.path !== key.path && modes[key.path])
      moves.push([key.path, now.path]);
  }
  if (moves.length) carry(moves);
  const ended = Object.keys(failed).filter((id) => !docs[id]);
  if (ended.length)
    useNoteViews.setState({
      failed: Object.fromEntries(Object.entries(failed).filter(([id]) => !ended.includes(id))),
    });
});
