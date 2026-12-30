import { create } from "zustand";
import type { ListGroup } from "./listRows";
import { folderOf } from "./notePaths";

interface NoteList {
  tab: "folders" | "tags" | "activity";
  collapsed: ReadonlySet<string>;
  folder?: string;
  tag?: string;
  query: string;
  select(folder?: string): void;
  /** Shows `folder` on the folders tab, opened up to it and selected (`""` is the top). */
  reveal(folder: string): void;
  /** Closed group heads; apart from `collapsed`, where a folder of the same name would collide. */
  closed: ReadonlySet<ListGroup>;
  allRecent: boolean;
  /** A row the tree has yet to scroll to. */
  revealed?: { folder: string };
  /** The folders of the tree last read. */
  folders?: ReadonlySet<string>;
}

/** What the notes list shows. Window memory: it stays while the list is closed. */
export const useNoteList = create<NoteList>((set) => ({
  tab: "folders",
  collapsed: new Set(),
  query: "",
  closed: new Set(),
  allRecent: false,
  select: (folder) => set({ folder }),
  reveal: (folder) =>
    set((state) => {
      const collapsed = new Set(state.collapsed);
      for (let path = folder; path; path = folderOf(path)) collapsed.delete(path);
      return {
        tab: "folders",
        query: "",
        collapsed,
        closed: flipped(state.closed, "folders", false),
        folder: folder || undefined,
        revealed: { folder },
      };
    }),
}));

/** A copy of `set` with `value` added or taken out; without `on` the other way round from now. */
export function flipped<T>(set: ReadonlySet<T>, value: T, on = !set.has(value)): ReadonlySet<T> {
  const next = new Set(set);
  if (on) next.add(value);
  else next.delete(value);
  return next;
}

let lists = 0;
/** The list says it is on screen; the result takes that back, and with the last one the chosen folder goes. */
export function listShown(): () => void {
  lists += 1;
  return () => {
    lists -= 1;
    // A remount (StrictMode) comes before this runs. If the tree was still
    // loading, a later visit must not scroll to the abandoned selection.
    queueMicrotask(() => {
      if (!lists) useNoteList.setState({ folder: undefined, revealed: undefined });
    });
  };
}

/** The folder [새 노트] uses: the chosen one while the list is on screen and it is still there, else the top. */
export function newNoteFolder(): string {
  const { folder, folders } = useNoteList.getState();
  return lists && folder && (!folders || folders.has(folder)) ? folder : "";
}
