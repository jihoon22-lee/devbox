import { Button } from "../../ui";
import { useAgentsUi } from "../agents/ui";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { noteTaskInfo, noteTaskPrompt } from "./noteTask";

export function NoteTaskButton({ path, title, selected }: { path: string; title: string; selected(): string }) {
  // Only whether there is a text: the text is read at the press.
  const there = useDocuments((state) => !!state.find(noteKey(path)));
  return (
    <Button
      disabled={!there}
      onClick={() => {
        const text = useDocuments.getState().find(noteKey(path))?.text;
        if (text === undefined) return;
        const part = selected();
        const draft = { ...noteTaskPrompt(text, part), note: noteTaskInfo(title, text, part) };
        // No active folder: a tool does not start in the folder the note is in.
        useAgentsUi.getState().setCreating(true, draft, null);
      }}
    >
      에이전트 작업 만들기
    </Button>
  );
}
