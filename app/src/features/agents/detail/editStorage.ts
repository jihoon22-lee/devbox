import { wasDeleted } from "../history/deleted";
import {
  type Alternatives,
  editedState,
  DRAFT_KEY as NAME,
  parsed,
  type QueueEditing,
  sameEdit,
  stored,
} from "./draftStorage";
import { writing } from "./writing";

export const storedEdits = () => stored()?.edits ?? {};
export const otherEdits = () => stored()?.alternatives ?? {};
export const editStored = (id: string, edit: QueueEditing) => {
  const saved = stored();
  return sameEdit(saved?.edits?.[id], edit) || !!saved?.alternatives?.[id]?.some((row) => sameEdit(row, edit));
};
/** Keep an edit written elsewhere since this box last read it, even before its storage event. */
export function writeEdit(
  publish: (alternatives: Alternatives) => void,
  task: string,
  edit: QueueEditing | undefined,
  before?: QueueEditing,
) {
  return writing(() => {
    if (wasDeleted(task)) return;
    try {
      const raw = localStorage.getItem(NAME);
      const saved = parsed(raw);
      if (raw !== null && !saved) return;
      const state = editedState(task, saved, edit, before);
      if (!state) return edit && editStored(task, edit);
      const value = JSON.stringify({ state, version: 0 });
      localStorage.setItem(NAME, value);
      publish(state.alternatives);
      return localStorage.getItem(NAME) === value;
    } catch {
      // Keep the independent local edit and require a durable copy on save.
    }
  });
}
