import type { EditorView } from "@codemirror/view";

interface Waiter {
  run(): void;
  dropped?(): void;
}

/** One for each view. It outlives the plugin, which a rebuilt editor makes again. */
export interface Watch {
  watcher?: object;
  document?: object;
  /** The element that is composed in. One that has left the editor composes nothing. */
  at?: Node;
  /** Runs between the end of a composition and the first moment a new one has not begun. */
  beat?: ReturnType<typeof setTimeout>;
  /** The `code` of a key pressed while composing and not released yet. */
  pressed?: string;
  waiting: Waiter[];
}
export const watches = new WeakMap<EditorView, Watch>();

/** Something is composed in this editor: in its text, a table cell or a field inside a block. */
export function composing(view: EditorView): boolean {
  const at = watches.get(view)?.at;
  return !!at && view.dom.contains(at);
}

/** Nothing is composed, and the last composition did not end just now. */
export function quiet(view: EditorView): boolean {
  return !composing(view) && watches.get(view)?.beat === undefined;
}

/**
 * Calls `run` at once, or once after the composition. Not when the editor is gone or shows another
 * document by then: `dropped` is called instead. The function returned takes the call back.
 */
export function whenQuiet(view: EditorView, run: () => void, dropped?: () => void): () => void {
  const watch = watches.get(view);
  if (!watch || quiet(view)) {
    run();
    return () => {};
  }
  const waiter: Waiter = { run, dropped };
  watch.waiting.push(waiter);
  return () => {
    watch.waiting = watch.waiting.filter((other) => other !== waiter);
  };
}
