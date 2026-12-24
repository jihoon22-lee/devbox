import { EditorView } from "@codemirror/view";
import type { RefObject } from "react";
import { Button } from "../../ui";
import { useAgentsUi } from "../agents/ui";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { noteTaskPrompt } from "./noteTask";
export function NoteTaskButton({ host, path }: { host: RefObject<HTMLElement | null>; path: string }) {
  // Only whether there is a text: the text is read at the press.
  const there = useDocuments((state) => !!state.find(noteKey(path)));
  return (
    <Button
      disabled={!there}
      onClick={() => {
        const text = useDocuments.getState().find(noteKey(path))?.text;
        if (text === undefined) return;
        const element = host.current?.querySelector<HTMLElement>(".cm-editor");
        const view = element ? EditorView.findFromDOM(element) : null;
        const selected =
          view?.state.selection.ranges
            .filter((range) => !range.empty)
            .map((range) => view.state.sliceDoc(range.from, range.to))
            .join("\n") ?? "";
        // No active folder: a tool does not start in the folder the note is in.
        useAgentsUi.getState().setCreating(true, noteTaskPrompt(text, selected), null);
      }}
    >
      에이전트 작업 만들기
    </Button>
  );
}
