import type { EditorState, StateEffect } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { replaceText } from "./editorExtensions";
import { useDocuments } from "./store";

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
    if (activeEditors.has(id) || doc.text === previous.docs[id]?.text) continue;
    const spec = replaceText(state, doc.text);
    if (!spec) continue;
    const change = state.update(spec);
    editorStates.set(id, change.state);
    const scroll = editorScrolls.get(id)?.map(change.changes);
    if (scroll) editorScrolls.set(id, scroll);
  }
});
