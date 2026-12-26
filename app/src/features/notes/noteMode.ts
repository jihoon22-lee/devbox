import { useEffect } from "react";
import { type DocumentsStore, useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { chosenView, type NoteMode, type NoteViews, useNoteViews } from "./noteViews";
import { textArrived } from "./useOutline";
import { READ_ONLY_REASONS } from "./whyLocked";

const NOT_CONNECTED = "데몬에 연결되면 볼 수 있습니다.";
export const EDIT_FAILED =
  "편집 보기에서 오류가 나 원문으로 바꿨습니다. 글은 그대로입니다. 노트를 닫았다 다시 열면 편집 보기를 다시 씁니다.";

/** Why the text of the note could not be read. A lease held elsewhere is no such reason. */
function unread({ find }: DocumentsStore, path: string): string | undefined {
  const reason = find(noteKey(path))?.readOnly?.reason;
  return reason && reason !== "leased_elsewhere" ? READ_ONLY_REASONS[reason] : undefined;
}

const failedIn = ({ failed }: NoteViews, docId: string | undefined) => !!docId && !!failed[docId];

/** The view the note is to be seen in. One whose edit view threw is shown as the source; one without text stays as it is. */
function modeOf(views: NoteViews, path: string, failed: boolean, without: boolean): NoteMode {
  const mode = chosenView(views, path);
  return without || (failed && mode === "edit") ? "source" : mode;
}

/** Why the view cannot be chosen now. `online`: the daemon, which draws the reading view, is there. */
export function whyNotView(path: string, mode: NoteMode, online: boolean): string | undefined {
  const docs = useDocuments.getState();
  const views = useNoteViews.getState();
  const without = unread(docs, path);
  if (without) return without;
  const failed = failedIn(views, docs.find(noteKey(path))?.id);
  if (mode === "edit" && failed) return EDIT_FAILED;
  return mode === "read" && !online && modeOf(views, path, failed, false) !== "read" ? NOT_CONNECTED : undefined;
}

/** The view of the note `path`, written down when its text is first there. */
export function useNoteMode(path: string): { mode: NoteMode; failed: boolean } {
  const docId = useDocuments((docs) => docs.find(noteKey(path))?.id);
  const without = useDocuments((docs) => !!unread(docs, path));
  const arrived = useDocuments((docs) => textArrived(docs.find(noteKey(path))));
  const failed = useNoteViews((views) => failedIn(views, docId));
  const mode = useNoteViews((views) => modeOf(views, path, failed, without));
  useEffect(() => {
    if (arrived) useNoteViews.getState().settle(path);
  }, [arrived, path]);
  return { mode, failed };
}
