import { isolateHistory } from "@codemirror/commands";
import type { LanguageSupport } from "@codemirror/language";
import { Compartment, EditorState, type Extension, Facet, type StateEffect, type Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { useCallback, useLayoutEffect, useMemo, useRef } from "react";
import type { DocKey } from "../../rpc/gen/rpc";
import { codeColors } from "../../ui/code/theme";
import { whenQuiet } from "./composition";
import type { DocumentText } from "./documentText";
import {
  documentExtensions,
  editing,
  editingSlot,
  fromStore,
  languageFor,
  languageSlot,
  placeholderState,
} from "./editorExtensions";
import { documentId, layerFailed, layerSlot, setStateSafely, updateSafely, withLayer } from "./editorLayer";
import {
  activeEditors,
  cacheEditor,
  cacheScroll,
  documentEdits,
  EDITABLE,
  editorSaves,
  editorScrolls,
  editorStates,
  failedLayers,
} from "./editorStates";
import { forgetText, initialText } from "./editorText";
import { keyId } from "./offlineJournal";
import { bringIn, flushOutside, fullText, heldChanges, needsQuiet, settled, takeOutside } from "./outsideText";
import { useDocuments } from "./store";

export interface EditorHostProps {
  docKey: DocKey;
  /** A language name or file name. */
  language?: string;
  /** A language of its own, in place of `language`. */
  languageSupport?: () => Promise<LanguageSupport>;
  /** Where the cursor of a document begins that this window shows for the first time. */
  start?(doc: Text): number;
  readOnly?: boolean;
  /** Ctrl+S. Defaults to saving the document through the store. */
  onSave?: () => void;
  ariaLabel?: string;
  /** Extra extensions for every document state (read when a document is first shown; use refs for live data). */
  extensions?: Extension;
  onView?: (view: EditorView | null) => void;
  /** What the edit view adds to a note: a module constant. Without it the slot stays empty. */
  layer?: Extension;
  /** Where the editor scrolls to: once for each new object, in the same transaction as a new `layer`. */
  place?: StateEffect<unknown>;
  /** The layer threw and is already off. Once for each document. */
  onLayerFailed?(error: unknown): void;
}

const edits = documentEdits.install(Facet, { forgetText, fullText, isolateHistory, needsQuiet, takeOutside });
const extraSlot = new Compartment();
const none: Extension = [];

/**
 * A document that is not on screen never runs the edit layer: its kept state is updated with no net
 * around it, and an extension that threw there would leave the old text to be saved over the newer one.
 * The layer goes back in when the document is shown. What is held from outside goes in after it is off.
 */
function leaveScreen(id: string, state: EditorState) {
  cacheEditor(id, settled(withLayer(state, undefined)));
}

/**
 * One CodeMirror view for every open document. Each document keeps its own `EditorState`
 * (and so its own undo history) and switching documents swaps it in with `setState` (AU-K1).
 */
export function EditorHost({
  docKey,
  language,
  languageSupport,
  start,
  readOnly = false,
  onSave,
  ariaLabel = "문서 편집기",
  extensions = none,
  onView,
  layer,
  place,
  onLayerFailed,
}: EditorHostProps) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const states = useRef(editorStates);
  const active = useRef<string | undefined>(undefined);
  const save = useRef(onSave);
  const extra = useRef(extensions);
  const first = useRef(start);
  const initialLabel = useRef(ariaLabel);
  const wantedLayer = useRef(layer);
  const placed = useRef<StateEffect<unknown>>(undefined);
  const tellFailed = useRef(onLayerFailed);
  const id = useDocuments((s) => {
    const wanted = keyId(docKey);
    return Object.values(s.docs).find((d) => keyId(d.key) === wanted)?.id;
  });
  const state = useDocuments((s) => (id ? s.docs[id]?.state : undefined));
  const loaded = state !== undefined && state !== "Loading";
  const windowClosing = useDocuments((s) => s.windowClosing);
  const closing = useDocuments((s) => !!(id && s.closingDocs[id]));
  const locked = readOnly || windowClosing || closing || !state || !EDITABLE.has(state);

  const access = useMemo(() => editing(locked, ariaLabel), [locked, ariaLabel]);
  const accessNow = useRef(access);

  useLayoutEffect(() => {
    save.current = onSave;
    extra.current = extensions;
    first.current = start;
    wantedLayer.current = layer;
    tellFailed.current = onLayerFailed;
    accessNow.current = access;
  }, [onSave, extensions, start, layer, onLayerFailed, access]);

  const reportFailure = useCallback((error: unknown) => {
    const shown = active.current;
    if (!shown || failedLayers.has(shown)) return;
    failedLayers.add(shown);
    tellFailed.current?.(error);
  }, []);

  // A kept scroll is put back at the editor's next measure. Until then the editor is still at the top and
  // must not be read: a remount (StrictMode) or a quick tab switch would keep that instead.
  const restoring = useRef(false);
  const keepScroll = useCallback((id: string, editor: EditorView) => {
    // A hidden editor is at no place either.
    if (restoring.current || !editor.scrollDOM.clientHeight) return;
    const scroll = editor.scrollSnapshot();
    const held = heldChanges(editor.state);
    // What is held goes into the kept state, so the place moves with it.
    cacheScroll(id, (held && scroll.map(held)) || scroll);
  }, []);

  useLayoutEffect(() => {
    if (!host.current) return;
    const created = new EditorView({
      parent: host.current,
      state: placeholderState(initialLabel.current),
      dispatchTransactions(transactions, editor) {
        const shown = active.current;
        const failures: unknown[] = [];
        const result = updateSafely(editor, transactions, (error) => failures.push(error));
        for (const tr of transactions)
          for (const effect of tr.effects) if (effect.is(layerFailed)) failures.push(effect.value);
        // A rebuilt editor ran no update listener, so what the user typed goes to the store from here.
        if (result === "rebuilt" && shown && transactions.some((tr) => tr.docChanged && !tr.annotation(fromStore)))
          useDocuments.getState().dispatch(shown, { type: "edit", text: fullText(editor.state) });
        if (active.current) cacheEditor(active.current, editor.state);
        // Last: the screen's callback may throw, and the text is with the store by now.
        for (const error of failures) reportFailure(error);
      },
    });
    view.current = created;
    // A hidden editor goes to its kept place only when it is seen, long after the measure that is waited for.
    const scrolled = () => {
      restoring.current = false;
    };
    created.scrollDOM.addEventListener("scroll", scrolled);
    const off = useDocuments.getState().registerEditor({
      apply(target, text, edits) {
        if (target === active.current) bringIn(created, text, edits);
      },
      deferReload(target, text, resume) {
        if (target !== active.current || !needsQuiet(created, text)) return false;
        // On a tab switch the inactive state takes the reload through the session pool.
        whenQuiet(created, resume, resume);
        return true;
      },
    });
    return () => {
      off();
      // Keep the active document's state (and history) for a remount (StrictMode runs effects twice).
      if (active.current) {
        leaveScreen(active.current, created.state);
        // While the editor is still in the page: the scroll is read from it.
        keepScroll(active.current, created);
        if (activeEditors.get(active.current) === created) activeEditors.delete(active.current);
      }
      active.current = undefined;
      view.current = null;
      created.destroy();
    };
  }, [keepScroll, reportFailure]);

  // Swap the document's own state in (never just its text), creating it on first show.
  useLayoutEffect(() => {
    const current = view.current;
    if (!current) return;
    if (active.current) {
      leaveScreen(active.current, current.state);
      if (activeEditors.get(active.current) === current) activeEditors.delete(active.current);
    }
    const docs = useDocuments.getState().docs;
    for (const known of [...states.current.keys()]) if (!docs[known]) states.current.delete(known);
    const doc = id ? docs[id] : undefined;
    if (!doc || !loaded) {
      active.current = undefined;
      current.setState(placeholderState(ariaLabel));
      return;
    }
    let next = states.current.get(doc.id);
    if (!next) {
      next = createState(doc.id, doc.text, ariaLabel, extra.current, first.current);
      states.current.set(doc.id, next);
    }
    active.current = doc.id;
    activeEditors.set(doc.id, current);
    editorSaves.set(doc.id, () =>
      save.current ? save.current() : useDocuments.getState().dispatch(doc.id, { type: "save" }),
    );
    // A kept state has no layer and the other slots as it left with them: all are matched before it is shown.
    next = next.update({
      effects: [extraSlot.reconfigure(extra.current), editingSlot.reconfigure(accessNow.current)],
    }).state;
    try {
      next = withLayer(next, failedLayers.has(doc.id) ? undefined : wantedLayer.current);
    } catch (error) {
      next = withLayer(next, undefined);
      console.error("note editor", error);
      reportFailure(error);
    }
    setStateSafely(current, next, reportFailure);
    // The matching slots below need no dispatch on return, so publish the installed state here.
    cacheEditor(doc.id, current.state);
    const scroll = editorScrolls.get(doc.id);
    restoring.current = !!scroll;
    if (scroll) {
      current.dispatch({ effects: scroll });
      current.requestMeasure({
        read: () => current.scrollDOM.clientHeight,
        write: (height) => {
          if (height) restoring.current = false;
        },
      });
    }
    return () => {
      // Here and not in the next run: the next document may be one to read, which hides the editor.
      if (active.current) keepScroll(active.current, current);
    };
  }, [id, loaded, ariaLabel, keepScroll, reportFailure]);

  useLayoutEffect(() => {
    const current = view.current;
    if (!current || !loaded || !id || active.current !== id) return;
    const wanted = (failedLayers.has(id) ? undefined : layer) ?? codeColors;
    const effects: StateEffect<unknown>[] = [];
    if (layerSlot.get(current.state) !== wanted) effects.push(layerSlot.reconfigure(wanted));
    if (place && place !== placed.current) {
      effects.push(place);
      restoring.current = false;
    }
    placed.current = place;
    if (effects.length) current.dispatch({ effects });
    // Measured now, so that the first paint is at the place.
    if (place && effects.includes(place)) current.lineBlockAtHeight(0);
  }, [id, loaded, layer, place]);

  useLayoutEffect(() => {
    const current = view.current;
    if (!current || !loaded || !id || active.current !== id) return;
    if (extraSlot.get(current.state) !== extensions) current.dispatch({ effects: extraSlot.reconfigure(extensions) });
    onView?.(current);
    return () => onView?.(null);
  }, [id, loaded, extensions, onView]);

  useLayoutEffect(() => {
    const current = view.current;
    if (!current || !loaded || !id || active.current !== id) return;
    // The lock breaks off a composition, so what waits for its end goes in first.
    if (locked) flushOutside(current);
    if (editingSlot.get(current.state) !== access) current.dispatch({ effects: editingSlot.reconfigure(access) });
  }, [id, loaded, locked, access]);

  useLayoutEffect(() => {
    const target = id;
    if (!target || !loaded || active.current !== target) return;
    let cancelled = false;
    void (languageSupport?.() ?? languageFor(language)).then(
      (support) => {
        if (cancelled) return;
        const wanted = support ?? none;
        const spec = { effects: languageSlot.reconfigure(wanted) };
        if (active.current === target) {
          const editor = view.current;
          if (editor && languageSlot.get(editor.state) !== wanted) editor.dispatch(spec);
        } else {
          const stored = states.current.get(target);
          if (stored) states.current.set(target, stored.update(spec).state);
        }
      },
      () => {
        // A missing parser chunk must not prevent viewing or editing the text.
      },
    );
    return () => {
      cancelled = true;
    };
  }, [id, loaded, language, languageSupport]);

  return <div ref={host} data-keyscope="editor" style={{ height: "100%" }} />;
}

function createState(
  id: string,
  text: string,
  label: string,
  extensions: Extension = [],
  start: (doc: Text) => number = () => 0,
): EditorState {
  const dispatch = useDocuments.getState().dispatch;
  const edit = (text: DocumentText) => dispatch(id, { type: "edit", text });
  const handlers = {
    edit,
    editLarge: useDocuments.getState().docs[id]?.policy.kind === "note" ? edit : undefined,
    save: () => {
      const save = editorSaves.get(id);
      if (save) save();
      else dispatch(id, { type: "save" });
    },
  };
  // Starts locked; the editing effect unlocks it for editable states.
  const { doc, extension } = initialText(text);
  return EditorState.create({
    doc,
    selection: { anchor: start(doc) },
    extensions: [
      extension,
      documentExtensions(handlers, true, label),
      extraSlot.of(extensions),
      documentId.of(id),
      edits,
    ],
  });
}
