import { type Extension, Facet, type StateEffect, type Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { openExternal } from "../../shell/external";
import { type MenuItem, useToasts } from "../../ui";
import { usePane } from "../../workbench/pane";
import { whenQuiet } from "../documents/composition";
import { EditorHost } from "../documents/EditorHost";
import { activeEditors, EDITABLE } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import type { Spot } from "./blocks/insert";
import { createSlot, type DatabaseSlot } from "./database/slot";
import { devboxHref } from "./devboxLinks";
import { hiddenAt } from "./editor/blocks";
import { rowNote, setRowNote } from "./editor/drawn/properties";
import { folds } from "./editor/folds";
import { noteHost } from "./editor/guard";
import { held } from "./editor/held";
import { start } from "./editor/touch";
import { foundRange, showFound } from "./foundPlace";
import { linkChange } from "./linkChange";
import type { NoteLink } from "./linkTarget";
import { noteLanguage } from "./markdown/language";
import { noteKey } from "./notePaths";
import { type PendingPlace, usePlace, usePlaces } from "./notePlace";
import { takeMade, textArrived, useNoteViews } from "./noteViews";
import { findHeading } from "./outline";
import { imagePaste } from "./pasteImage";
import { liftMarks } from "./readMarks";
import { sanitizePreview } from "./safeHtml";
import { linkPlacement } from "./subPage";
import { headingNow, useOutline } from "./useOutline";
import { type WikiCandidate, wikiCompletion } from "./wikiComplete";

const links = linkPlacement.install(Facet, linkChange);

/**
 * The note editor: the shared `EditorHost` (one view, one state per note) with Markdown,
 * `[[` completion from the vault list and image paste (`notes.attach`). `NoteView` opens the
 * note; its undo history lives as long as its session.
 */
export function NoteEditor({
  path,
  candidates,
  hidden = false,
  waitingForRead = false,
  layer,
  place: placed,
  onLayerFailed,
  onFollow,
  database,
  isRow = false,
  onSource,
  onNewDatabase,
  onMenu,
  goTo,
  goToFound,
  arrived: seen = true,
}: {
  path: string;
  candidates: WikiCandidate[];
  /** The note is read: the editor only holds its text. */
  hidden?: boolean;
  /** The editor stays visible until the reader has something to show. */
  waitingForRead?: boolean;
  layer?: Extension;
  /** Where the editor goes together with `layer`. */
  place?: StateEffect<unknown>;
  onLayerFailed?(error: unknown): void;
  isRow?: boolean;
  database?: DatabaseSlot;
  onSource?(pos: number): void;
  onNewDatabase?(spot: Spot): void;
  /** A link of the text is opened that does not lead to the web. */
  onFollow?(link: NoteLink): void;
  /** The menu of a block is opened at a point of the screen. */
  onMenu?(at: { x: number; y: number }, items: MenuItem[], label?: string): void;
  /** Goes to a place of the text in the view that stands before the editor. */
  goTo?(at: number): void;
  goToFound?(at: number | undefined): void;
  /** Whether what is on the screen can go to a place yet. */
  arrived?: boolean;
}) {
  const { client } = useRpcSession();
  const key = useMemo(() => noteKey(path), [path]);
  const current = useRef(path);
  const items = useRef(candidates);
  const source = useRef(onSource);
  const createDatabase = useRef(onNewDatabase);
  const followed = useRef(onFollow);
  const opened = useRef(onMenu);
  useLayoutEffect(() => {
    current.current = path;
    items.current = candidates;
    source.current = onSource;
    createDatabase.current = onNewDatabase;
    followed.current = onFollow;
    opened.current = onMenu;
  });
  const said = useRef<number>(undefined);
  const { key: pane, focusRequest, holdsFocus } = usePane();
  const [view, setView] = useState<EditorView | null>(null);
  useEffect(() => {
    if (!view || hidden || focusRequest === undefined || !holdsFocus()) return;
    if (!waitingForRead) return view.focus();
    // A cached drawing replaces the editor in the next layout pass. If the reader
    // still needs a response, keep typing in the visible editor before the next key.
    let pending = true;
    queueMicrotask(() => {
      if (pending && holdsFocus()) view.focus();
    });
    return () => {
      pending = false;
    };
  }, [view, hidden, waitingForRead, focusRequest, holdsFocus]);
  useLayoutEffect(() => {
    if (!view) return;
    return whenQuiet(view, () => {
      const doc = useDocuments.getState().find(key);
      // Returning from source can leave a selection in the hidden prefix.
      const current = view.state.field(rowNote, false);
      if (doc && activeEditors.get(doc.id) === view && current !== undefined && (current !== isRow || (layer && isRow)))
        view.dispatch({ effects: setRowNote.of(isRow) });
    });
  }, [view, key, isRow, layer]);
  const place = usePlaces((state) => state.places[path]);
  const named = !!place && "heading" in place;
  const outline = useOutline(path, named);
  const arrived = useDocuments((state) => textArrived(state.find(key)));
  // After the view shows this note, and so after the scroll a pane puts back.
  const go = (to: PendingPlace) => {
    if (!view) return;
    const doc = useDocuments.getState().find(key);
    if (!doc || activeEditors.get(doc.id) !== view) return;
    if ("found" in to) {
      if (goToFound) return goToFound(foundRange(view.state.doc, to.found)?.from);
      const focus = view.hasFocus || (pane && holdsFocus()) || document.activeElement === to.origin;
      return showFound(view, to.found, focus);
    }
    let at: number | undefined;
    if ("at" in to) at = Math.min(to.at, view.state.doc.length);
    else {
      const heading = outline && findHeading(outline, to.heading);
      if (outline && heading) at = headingNow(view.state, outline, outline.indexOf(heading))?.at;
      if (at === undefined)
        useToasts.getState().push({ tone: "warn", title: `‘${to.heading}’ 제목을 찾지 못했습니다.` });
    }
    if (at === undefined) return;
    if (goTo) return goTo(at);
    // The cursor stays unless the target needs it to open a fold.
    const fold = hiddenAt(view.state, at);
    const hidden = fold && fold.from < at;
    view.dispatch({
      selection: hidden ? { anchor: at } : undefined,
      userEvent: hidden ? "select.place" : undefined,
      effects: EditorView.scrollIntoView(at, { y: "start" }),
    });
  };
  usePlace(path, !!view && arrived && seen && (!named || !!outline), go, view);
  const extensions = useMemo<Extension>(
    () => [
      // Here, so that the source view does not unfold the note.
      folds,
      // Inactive tabs shed the edit layer. Keep the cell position in the document state.
      held,
      rowNote,
      links,
      noteHost.of({
        database: database ?? createSlot(),
        newDatabase: (spot) => createDatabase.current?.(spot),
        source: (pos) => source.current?.(pos),
        docId: () => useDocuments.getState().find(noteKey(current.current))?.id,
        async render(text, signal) {
          const path = current.current;
          const id = this.docId();
          const { html } = await client.call("notes.render", { path, text }, { signal });
          signal?.throwIfAborted();
          if (!id || id !== this.docId() || path !== current.current) throw new Error("Note changed");
          const fragment = sanitizePreview(html);
          liftMarks(fragment);
          return fragment;
        },
        copy(text) {
          void Promise.resolve()
            .then(() => navigator.clipboard.writeText(text))
            .then(
              () => useToasts.getState().push({ tone: "ok", title: "코드를 복사했습니다" }),
              () => useToasts.getState().push({ tone: "warn", title: "클립보드에 복사하지 못했습니다" }),
            );
        },
        // `EditorHost` tells of the failure.
        leave() {},
        follow(link) {
          if (link.kind === "web") void openExternal(link.href);
          else followed.current?.(link.kind === "devbox" ? { kind: "md", href: devboxHref(link.link) } : link);
        },
        menu: (at, items, label) => opened.current?.(at, items, label),
        say(title, toSource) {
          const { push, dismiss } = useToasts.getState();
          const over = () => said.current !== undefined && dismiss(said.current);
          // A key that is held down says it many times.
          over();
          // The editor may show another note when the button is pressed.
          const at = current.current;
          const run = () => {
            over();
            useNoteViews.getState().choose(at, "source");
          };
          said.current = push({ tone: "warn", title, action: toSource ? { label: "원문으로 보기", run } : undefined });
        },
      }),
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
    [client, database],
  );
  const first = useCallback((doc: Text) => (takeMade(path) ? doc.length : start(doc)), [path]);
  return (
    <EditorHost
      docKey={key}
      languageSupport={noteLanguage}
      start={first}
      ariaLabel="노트 편집기"
      extensions={extensions}
      onView={setView}
      layer={layer}
      place={placed}
      onLayerFailed={onLayerFailed}
    />
  );
}
