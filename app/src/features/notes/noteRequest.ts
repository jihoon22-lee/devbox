import { useLayoutEffect } from "react";
import { activeEditors } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";

export const WAIT_FOR_EDITOR = "노트 편집기가 열리면 다시 시도해 주세요.";

/** The daemon can finish opening the document before this window has loaded the editor. */
export function whyNoEditor(path: string): string | undefined {
  const doc = useDocuments.getState().find(noteKey(path));
  return doc && activeEditors.has(doc.id) ? undefined : WAIT_FOR_EDITOR;
}

/** Only the mounted pane gets the request. A later visit to the same path never replays it. */
export function noteRequest<T = void>() {
  const targets = new Map<string, (value: T) => void>();
  function useRequest(path: string, receive: (value: T) => void) {
    useLayoutEffect(() => {
      targets.set(path, receive);
      return () => {
        if (targets.get(path) === receive) targets.delete(path);
      };
    }, [path, receive]);
  }
  return { ask: (path: string, value: T) => targets.get(path)?.(value), useRequest };
}
