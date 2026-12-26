import { create } from "zustand";
import type { InsertSource } from "../../rpc/gen/rpc";

/** A text picked for a note, as it was shown at that moment, and the names of where it came from. */
export interface Parcel {
  text: string;
  sources: Promise<InsertSource[]>;
}

/** What the window "노트로 보내기" of this app window is open for. `NotesCommands` draws it. */
export const useSendToNote = create<{ parcel?: Parcel }>(() => ({}));

/** Opens "노트로 보내기". One that is open already may have a request on its way, and stays. */
export function sendToNote(parcel: Parcel): void {
  if (!useSendToNote.getState().parcel) useSendToNote.setState({ parcel });
}

/** The Markdown of an answer in the conversation of `task`. */
export const answerParcel = (task: { id: string; title: string }, markdown: string): Parcel => ({
  text: markdown,
  sources: Promise.resolve([{ kind: "task", id: task.id, label: task.title }]),
});
