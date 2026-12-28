import type { isolateHistory } from "@codemirror/commands";
import { type EditorState, Facet, type StateEffect, type Transaction } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { forgetText } from "./editorText";
import type { DocState } from "./machine";
import type { fullText, needsQuiet, takeOutside } from "./outsideText";
import { useDocuments } from "./store";

/** The editor installs these operations once. A hidden document keeps them with its history. */
type Edits = {
  takeOutside: typeof takeOutside;
  needsQuiet: typeof needsQuiet;
  fullText: typeof fullText;
  isolateHistory: typeof isolateHistory;
};

export const documentEdits = Facet.define<Edits, Edits | undefined>({
  static: true,
  combine: (values) => values[0],
});

export function editsFor(state: EditorState): Edits {
  const edits = state.facet(documentEdits);
  if (!edits) throw new Error("Missing document editor extensions");
  return edits;
}

export const EDITABLE: ReadonlySet<DocState> = new Set<DocState>(["Clean", "Dirty", "Saving", "Conflict", "Orphaned"]);

/** Window/document-session lifetime, independent of section or split-pane mounts. */
export const editorStates = new Map<string, EditorState>();
/** Where each document that is not on screen was scrolled to (`EditorView.scrollSnapshot`). */
export const editorScrolls = new Map<string, StateEffect<unknown>>();
export const activeEditors = new Map<string, EditorView>();
export const editorSaves = new Map<string, (() => void) | undefined>();
/** Documents whose editor extensions failed: they stay without them until they are closed. */
export const failedLayers = new Set<string>();
export function cacheEditor(id: string, state: EditorState) {
  if (useDocuments.getState().docs[id]) editorStates.set(id, state);
}
export function cacheScroll(id: string, scroll: StateEffect<unknown>) {
  if (useDocuments.getState().docs[id]) editorScrolls.set(id, scroll);
}
/** The scroll snapshot of a hidden document belongs to the same text as its saved state. */
export function cacheHiddenEdits(id: string, updates: readonly Transaction[]) {
  let scroll = editorScrolls.get(id);
  for (const change of updates) {
    editorStates.set(id, change.state);
    scroll = scroll?.map(change.changes);
  }
  if (scroll) editorScrolls.set(id, scroll);
}
useDocuments.subscribe(({ docs }, previous) => {
  if (docs === previous.docs) return;
  for (const [id, state] of editorStates) {
    const doc = docs[id];
    if (!doc) {
      editorStates.delete(id);
      editorSaves.delete(id);
      editorScrolls.delete(id);
      failedLayers.delete(id);
      continue;
    }
    // Only the changed buffer needs a CodeMirror transaction. Serializing every
    // inactive document here would make each keystroke scale with all open text.
    if (activeEditors.has(id) || doc === previous.docs[id] || doc.text === previous.docs[id]?.text) continue;
    forgetText(state);
    const updates = editsFor(state).takeOutside(state, doc.text);
    if (!updates) continue;
    cacheHiddenEdits(id, updates);
  }
});
