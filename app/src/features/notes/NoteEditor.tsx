import type { Extension } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { useEffect, useMemo, useRef, useState } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useToasts } from "../../ui";
import { usePane } from "../../workbench/pane";
import { EDITABLE, EditorHost } from "../documents/EditorHost";
import { activeEditors } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { imagePaste } from "./pasteImage";
import { type WikiCandidate, wikiCompletion } from "./wikiComplete";

/**
 * The note editor: the shared `EditorHost` (one view, one state per note) with Markdown,
 * `[[` completion from the vault list and image paste (`notes.attach`). `NoteView` opens the
 * note; its undo history lives as long as its session.
 */
export function NoteEditor({ path, candidates }: { path: string; candidates: WikiCandidate[] }) {
  const { client } = useRpcSession();
  const key = useMemo(() => noteKey(path), [path]);
  const current = useRef(path);
  const items = useRef(candidates);
  useEffect(() => {
    current.current = path;
    items.current = candidates;
  });
  const { focusRequest, holdsFocus } = usePane();
  const [view, setView] = useState<EditorView | null>(null);
  useEffect(() => {
    if (view && focusRequest !== undefined && holdsFocus()) view.focus();
  }, [view, focusRequest, holdsFocus]);
  const extensions = useMemo<Extension>(
    () => [
      wikiCompletion(
        () => items.current,
        () => current.current,
      ),
      imagePaste(() => {
        const at = current.current;
        const original = useDocuments.getState().find(noteKey(at));
        if (!original) return null;
        const { id, leaseId } = original;
        return {
          notePath: at,
          attach: (params) => client.call("notes.attach", params),
          onError: (title) => useToasts.getState().push({ tone: "danger", title }),
          // The same view can already show a replacement document at the same path.
          // Check the store synchronously, even before React has applied its read-only state.
          stillCurrent: (view) => {
            const store = useDocuments.getState();
            const doc = store.find(noteKey(at));
            return (
              current.current === at &&
              doc?.id === id &&
              doc.leaseId === leaseId &&
              activeEditors.get(id) === view &&
              EDITABLE.has(doc.state) &&
              !store.windowClosing &&
              !store.closingDocs[id]
            );
          },
        };
      }),
    ],
    [client],
  );
  return <EditorHost docKey={key} ariaLabel="노트 편집기" extensions={extensions} onView={setView} />;
}
