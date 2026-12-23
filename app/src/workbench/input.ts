import { activePane, findPane, keepTab } from "./layout";
import { changeLayout, useWorkbench } from "./store";
import { targetKey } from "./target";

/** The pane the user was last in, and how often they typed or went to another one. */
let at: string | undefined;
let moves = 0;
let composition: Node | undefined;

const element = (target: EventTarget | null) => (target instanceof Element ? target : null);
const paneOf = (target: EventTarget | null) =>
  element(target)?.closest("[data-pane-target]")?.getAttribute("data-pane-target") ?? undefined;

/** A field, an editor or a shell: where keys write text. */
const WRITABLE =
  'textarea, input:not([type="checkbox"], [type="radio"], [type="button"], [type="range"]), ' +
  '[contenteditable]:not([contenteditable="false"]), [data-keyscope="terminal"], [data-keyscope="editor"]';

/** xterm takes the keys itself, so a shell gives no `input` event: the key tells. */
function writes(event: Event): boolean {
  if (!(event instanceof KeyboardEvent)) return true;
  if (event.metaKey) return false;
  if (event.ctrlKey) return event.code === "KeyV" && !event.altKey;
  if (event.shiftKey && event.key === "Insert") return true;
  return !event.altKey && event.key.length === 1;
}

function typed(event: Event) {
  if (!element(event.target)?.closest(WRITABLE) || !writes(event)) return;
  moves += 1;
  const key = paneOf(event.target);
  if (!key) return;
  const tab = findPane(useWorkbench.getState().layout, key)?.tab;
  if (tab?.preview) changeLayout((layout) => keepTab(layout, tab.id));
}
function visited(event: Event) {
  const key = paneOf(event.target);
  if (!key || key === at) return;
  at = key;
  moves += 1;
}
function began(event: Event) {
  composition = event.target instanceof Node ? event.target : undefined;
  typed(event);
}
function ended() {
  composition = undefined;
}

/** Watches what is typed and composed anywhere in the window. */
export function watchInput(target: Window): () => void {
  const listeners: [string, (event: Event) => void][] = [
    ["keydown", typed],
    ["paste", typed],
    ["input", typed],
    ["compositionstart", began],
    ["compositionend", ended],
    ["focusin", visited],
  ];
  for (const [type, listener] of listeners) target.addEventListener(type, listener, true);
  return () => {
    for (const [type, listener] of listeners) target.removeEventListener(type, listener, true);
    composition = undefined;
  };
}

export function composing(): boolean {
  return !!composition?.isConnected;
}

export function startedHere(): () => boolean {
  const active = activePane(useWorkbench.getState().layout);
  at = active && targetKey(active);
  const then = moves;
  return () => moves === then;
}
