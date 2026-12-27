import { create } from "zustand";
import { whyNotView } from "./noteMode";
import { chosenView, useNoteViews } from "./noteViews";
import { whyLocked } from "./whyLocked";

/** The palette asks the screen of the note `path` for the menu, or for the list of blocks to put in. */
export const useBlockMenuAsk = create<{ path?: string; insert?: boolean }>(() => ({}));
export const askBlockMenu = (path: string) => useBlockMenuAsk.setState({ path, insert: false });
export const askInsert = (path: string) => useBlockMenuAsk.setState({ path, insert: true });

/** Why the note has neither of them now: only the edit view has. */
export function whyNoBlockMenu(path: string): string | undefined {
  const editing = chosenView(useNoteViews.getState(), path) === "edit";
  return whyLocked(path) ?? whyNotView(path, "edit", true) ?? (editing ? undefined : "편집 보기에서 열 수 있습니다.");
}
