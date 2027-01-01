import { EditorView } from "@codemirror/view";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DocKey } from "../../../rpc/gen/rpc";
import { useKept } from "../../../workbench/kept";
import { usePane } from "../../../workbench/pane";
import { CollectButton } from "../../agents/context/ContextButton";
import { capture } from "../../agents/context/sources";
import { EditorHost } from "../../documents/EditorHost";
import { keyId } from "../../documents/offlineJournal";
import { useDocuments } from "../../documents/store";
import { useOpenDocument } from "../../documents/useOpenDocument";
import { CompareView } from "../../notes/CompareView";
import { OpenError, ReadOnlyBar, SaveError } from "../../notes/ReadOnlyBar";
import { RecoveryView } from "../../notes/RecoveryView";
import { SaveStatus } from "../../notes/SaveStatus";
import { sendToTransforms } from "../../tools/transforms/handoff";
import { Preview } from "../Preview";
import { recordPosition, savedPosition } from "../positions";
import { canPreview } from "../previewHelpers";
import s from "../source.module.css";
import { consumedLocation } from "../store";
import { codeExtensions } from "./extensions";
import { LspStatus } from "./LspStatus";
import { detectIndent, detectLanguage } from "./languages";
import { type CodeLocation, offsetAt } from "./location";
import { useEditorLsp } from "./lsp";
import { caretOffset } from "./position";

const CODE = { kind: "code" } as const;

function scrollPosition(view: EditorView) {
  return { top: Math.max(0, view.scrollDOM.scrollTop), left: Math.max(0, view.scrollDOM.scrollLeft) };
}

export function CodeEditor({
  docKey,
  location,
  restored = false,
}: {
  docKey: DocKey;
  location?: CodeLocation & { request?: number };
  restored?: boolean;
}) {
  const [preview, setPreview] = useKept("preview", false);
  const viewRef = useRef<EditorView | null>(null);
  const [hasSelection, setHasSelection] = useState(false);
  const id = keyId(docKey);
  const key = useMemo(() => ({ root: docKey.root, path: docKey.path }), [docKey.root, docKey.path]);
  const selectionUpdates = useMemo(
    () => [
      EditorView.updateListener.of((update) => {
        if (update.selectionSet || update.docChanged) {
          setHasSelection(update.state.selection.ranges.some((range) => !range.empty));
          recordPosition(key, { head: update.state.selection.main.head });
        }
      }),
      EditorView.domEventHandlers({
        scroll(event, view) {
          if (event.target === view.scrollDOM) recordPosition(key, scrollPosition(view));
        },
      }),
    ],
    [key],
  );
  const doc = useDocuments((state) => Object.values(state.docs).find((item) => keyId(item.key) === id));
  useOpenDocument(key, CODE);
  const { focusRequest, holdsFocus } = usePane();
  const [view, setView] = useState<EditorView | null>(null);
  useEffect(() => {
    if (view && focusRequest !== undefined && holdsFocus()) view.focus();
  }, [view, focusRequest, holdsFocus]);
  // Restoring a tab must not spawn a language server without user interaction.
  const [engaged, setEngaged] = useState(false);
  const lsp = useEditorLsp(key, !restored || engaged);
  const indent = detectIndent(doc?.text ?? "");
  const extensions = useMemo(
    () => [codeExtensions(indent), lsp.extension, selectionUpdates],
    [indent, lsp.extension, selectionUpdates],
  );
  const lastLocation = useRef<string | undefined>(undefined);
  const instance = doc?.id;
  const displayed = useRef<{ view: EditorView; id: string; instance: string } | undefined>(undefined);
  const onView = useCallback(
    (view: EditorView | null) => {
      viewRef.current = view;
      setView(view);
      setHasSelection(view?.state.selection.ranges.some((range) => !range.empty) ?? false);
      if (!view || !instance) return;
      const first =
        displayed.current?.view !== view || displayed.current?.id !== id || displayed.current?.instance !== instance;
      displayed.current = { view, id, instance };
      const saved = first ? savedPosition(key, instance) : undefined;
      if (!location) {
        // Without a saved value what the editor kept of itself stays.
        if (!saved?.value) return;
        if (saved.initial) {
          const anchor = caretOffset(view.state, saved.value.head);
          view.dispatch({ selection: { anchor } });
        }
        view.scrollDOM.scrollTop = saved.value.top;
        view.scrollDOM.scrollLeft = saved.value.left;
        recordPosition(key, { head: view.state.selection.main.head });
        return;
      }
      const request = JSON.stringify([id, location]);
      if (lastLocation.current === request) return;
      lastLocation.current = request;
      const anchor = caretOffset(view.state, offsetAt(view.state, location));
      view.dispatch({ selection: { anchor }, effects: EditorView.scrollIntoView(anchor, { y: "center" }) });
      // The answer may come after the user went to another pane.
      if (holdsFocus()) view.focus();
      // A link already in view never emits a scroll event to replace the old offsets.
      recordPosition(key, { head: view.state.selection.main.head, ...scrollPosition(view) });
      if (location.request !== undefined) consumedLocation(id, location.request);
    },
    [id, instance, key, location, holdsFocus],
  );
  return (
    <article className={s.editor} aria-label={`파일 ${key.path}`}>
      <header className={s.editorHeader}>
        <span title={key.path}>{key.path}</span>
        <SaveStatus docKey={key} />
        {hasSelection && (
          <CollectButton
            label="선택한 코드 담기"
            read={async (client) => {
              const view = viewRef.current;
              if (
                !view ||
                view.composing ||
                view.state.selection.ranges.length !== 1 ||
                !key.root.startsWith("project:")
              )
                throw new Error("selection");
              const { from, to, empty } = view.state.selection.main;
              if (empty) throw new Error("selection");
              const doc = view.state.doc,
                first = doc.lineAt(from),
                last = doc.lineAt(to - 1);
              return capture(client, {
                kind: "file",
                target: key.path,
                root: key.root,
                projectId: key.root.slice(8),
                start: first.number,
                end: last.number,
                startColumn: from - first.from,
                endColumn: to - last.from,
                excerpt: doc.sliceString(from, to, "\n"),
              });
            }}
          />
        )}
        <button
          type="button"
          disabled={!hasSelection}
          onClick={() => {
            const view = viewRef.current;
            if (!view) return;
            // CodeMirror orders ranges by document position; empty cursors contribute no text.
            const text = view.state.selection.ranges
              .filter((range) => !range.empty)
              .map((range) => view.state.sliceDoc(range.from, range.to))
              .join("\n");
            void sendToTransforms(text, "editor");
          }}
        >
          선택을 변환 도구로 보내기
        </button>
        {canPreview(key.path) && (
          <button type="button" aria-pressed={preview} onClick={() => setPreview((open) => !open)}>
            미리보기
          </button>
        )}
      </header>
      {lsp.language && (
        <LspStatus key={`${key.root}:${lsp.language}`} projectId={key.root.slice(8)} language={lsp.language} />
      )}
      {lsp.message && <p role="status">{lsp.message}</p>}
      <OpenError docKey={key} />
      <ReadOnlyBar docKey={key} />
      <SaveError docKey={key} />
      <CompareView docKey={key} />
      <RecoveryView docKey={key} />
      {doc?.state === "Orphaned" && <p role="status">파일이 삭제되었습니다. 저장하면 현재 내용을 다시 만듭니다.</p>}
      <div className={`${s.editorBody} ${preview && canPreview(key.path) ? s.withPreview : ""}`}>
        <div
          className={s.codePane}
          onPointerDownCapture={() => setEngaged(true)}
          onKeyDownCapture={() => setEngaged(true)}
        >
          <EditorHost
            docKey={key}
            language={detectLanguage(key.path, doc?.text ?? "")}
            ariaLabel="코드 편집기"
            extensions={extensions}
            onView={onView}
          />
        </div>
        {preview && canPreview(key.path) && doc && (
          <div className={s.sourcePreview}>
            <Preview docKey={key} text={doc.text} />
          </div>
        )}
      </div>
    </article>
  );
}
