/** Whether something is composed anywhere in an editor, and what has to wait until it is not. */
import { type Extension, StateField } from "@codemirror/state";
import { EditorView, ViewPlugin } from "@codemirror/view";

interface Waiter {
  run(): void;
  dropped?(): void;
}

/** One for each view. It outlives the plugin, which a rebuilt editor makes again. */
interface Watch {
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
const watches = new WeakMap<EditorView, Watch>();

/** Tells documents apart: one object for each state that was created, whatever became of it since. */
const identity = StateField.define<object>({ create: () => ({}), update: (value) => value });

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

/** The keydown that is handled now is of a key that was pressed while composing. True until its release. */
export function heldSinceComposing(view: EditorView): boolean {
  return watches.get(view)?.pressed !== undefined;
}

/** Leaves the field with an open syllable and comes back. The browser closes the syllable, and the text keeps it. */
export function closeSyllable() {
  const field = document.activeElement as HTMLElement | null;
  field?.blur();
  field?.focus({ preventScroll: true });
}

// The commit and the next preview can be separate browser tasks within
// the same key press. A release usually comes first. Bound a lost keyup.
const LOST_RELEASE_MS = 50;

function startBeat(view: EditorView, watch: Watch, delay = 0) {
  clearTimeout(watch.beat);
  watch.beat = setTimeout(() => {
    watch.beat = undefined;
    while (quiet(view)) {
      const next = watch.waiting.shift();
      if (!next) return;
      next.run();
    }
  }, delay);
}

/**
 * Chromium drops a composition without `compositionend` when the text it is in is replaced or locked.
 * CodeMirror and the workbench count on that event as well, so it is sent for all of them.
 */
function lose(view: EditorView, watch: Watch) {
  if (!watch.at) return;
  watch.at = undefined;
  view.contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
}

function drop(watch: Watch) {
  for (const { dropped } of watch.waiting.splice(0)) dropped?.();
}

/** A database input can still edit another file while its parent note is locked. */
function locked(view: EditorView, at: Node) {
  if (!view.contentDOM.contains(at)) return false;
  const surface = (at instanceof Element ? at : at.parentElement)?.closest("input,textarea,[contenteditable]");
  if (surface instanceof HTMLInputElement || surface instanceof HTMLTextAreaElement)
    return surface.disabled || surface.readOnly;
  if (surface && surface !== view.contentDOM) return surface.getAttribute("contenteditable") === "false";
  return !view.state.facet(EditorView.editable);
}

type Keys = Pick<Watch, "at" | "pressed">;
function listenKeys(dom: HTMLElement, keys: Keys, start?: () => void, end?: () => void, release?: () => void) {
  const listeners = {
    compositionstart(event: Event) {
      keys.at = event.target as Node;
      start?.();
    },
    compositionend() {
      keys.at = undefined;
      end?.();
    },
    keydown(event: Event) {
      const { code, key, isComposing, keyCode } = event as KeyboardEvent;
      const physical = code || key;
      if (isComposing || keyCode === 229 || dom.contains(keys.at ?? null)) keys.pressed = physical;
      else if (physical !== keys.pressed) keys.pressed = undefined;
    },
    keyup(event: Event) {
      const { code, key } = event as KeyboardEvent;
      if ((code || key) === keys.pressed) {
        keys.pressed = undefined;
        release?.();
      }
    },
  };
  for (const [type, listener] of Object.entries(listeners)) dom.addEventListener(type, listener, true);
  return () => {
    for (const [type, listener] of Object.entries(listeners)) dom.removeEventListener(type, listener, true);
  };
}

export function watchKeys(dom: HTMLElement) {
  const keys: Keys = {};
  const stop = listenKeys(dom, keys);
  return { composing: () => !!keys.at && dom.contains(keys.at), held: () => keys.pressed !== undefined, stop };
}

/** On `view.dom` and before the others: CodeMirror's own handlers are not called for keys of a composition. */
export const watchComposition: Extension = [
  identity,
  ViewPlugin.define((view) => {
    const watcher = {};
    const document = view.state.field(identity);
    const watch: Watch = watches.get(view) ?? { waiting: [] };
    watches.set(view, watch);
    if (watch.document !== document) {
      const former: Watch = { waiting: watch.waiting };
      watch.waiting = [];
      // Later, because the editor is in the middle of taking its new state.
      queueMicrotask(() => drop(former));
    }
    // A new state has drawn all of the text again, also for the same document.
    if (watch.at) queueMicrotask(() => lose(view, watch));
    watch.watcher = watcher;
    watch.document = document;

    const stop = listenKeys(
      view.dom,
      watch,
      () => {
        clearTimeout(watch.beat);
        watch.beat = undefined;
      },
      () => startBeat(view, watch, watch.pressed === undefined ? 0 : LOST_RELEASE_MS),
      () => {
        if (watch.beat !== undefined && !watch.at) startBeat(view, watch);
      },
    );
    return {
      update() {
        if (!watch.at && !watch.waiting.length) return;
        // Later, because the editor draws after this, and may take the element composed in out of the page.
        queueMicrotask(() => {
          const { at } = watch;
          if (at && locked(view, at)) lose(view, watch);
          // No end comes for an element that is gone.
          else if (watch.waiting.length && quiet(view)) startBeat(view, watch);
        });
      },
      destroy() {
        stop();
        // A rebuilt editor has a new watcher by then.
        queueMicrotask(() => {
          if (watch.watcher !== watcher) return;
          lose(view, watch);
          drop(watch);
        });
      },
    };
  }),
];
