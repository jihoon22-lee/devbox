import { whyNotView } from "./noteMode";
import { noteRequest, whyNoEditor } from "./noteRequest";
import { chosenView, useNoteViews } from "./noteViews";
import { whyLocked } from "./whyLocked";

/** The palette asks the screen of the note `path` for the menu, or for the list of blocks to put in. */
const { ask, useRequest } = noteRequest<"menu" | "insert">();
export const useBlockMenuAsk = useRequest;
export const askBlockMenu = (path: string) => ask(path, "menu");
export const askInsert = (path: string) => ask(path, "insert");

/** Why the note has neither of them now: only the edit view has. */
export function whyNoBlockMenu(path: string): string | undefined {
  const editing = chosenView(useNoteViews.getState(), path) === "edit";
  return (
    whyLocked(path) ?? whyNotView(path, "edit", true) ?? (editing ? whyNoEditor(path) : "편집 보기에서 열 수 있습니다.")
  );
}
