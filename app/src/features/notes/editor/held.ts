import { syntaxTree } from "@codemirror/language";
import { type Extension, StateEffect, type Transaction } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { codeColors } from "../../../ui/code/theme";
import { composing } from "../../documents/composition";
import { fromStore } from "../../documents/editorExtensions";
import { layerSlot } from "../../documents/editorLayer";
import { nestedCursor } from "../../documents/outsideText";
import { field, on, plugin, soon } from "./guard";
import { cellHistory, destination, restoredCell } from "./table/history";

export interface Held {
  from: number;
  at: number;
}
export const hold = StateEffect.define<Held | null>();

export function inSource(state: Transaction["startState"]) {
  return layerSlot.get(state) === codeColors;
}

/** History restores the editor's selection, but not the browser's selection in a cell. */
function restored(tr: Transaction): Held | null {
  const { head, empty } = tr.newSelection.main;
  if (inSource(tr.startState) || !(tr.isUserEvent("undo") || tr.isUserEvent("redo"))) return null;
  const cell = destination(tr);
  if (cell !== undefined) return cell && restoredCell(tr, cell);
  if (!empty) return null;
  const node = syntaxTree(tr.state).topNode.childAfter(head);
  if (node?.name !== "Table" || tr.newDoc.lineAt(node.from).from !== head) return null;
  let at = head;
  tr.changes.iterChangedRanges((_a, _b, from, to) => {
    if (from <= node.to && to >= node.from) at = Math.min(to, node.to);
  });
  return { from: head, at };
}

export const held = field<Held | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(hold)) return effect.value;
    if (tr.selection && !tr.annotation(fromStore)) return restored(tr);
    if (!value || !tr.docChanged) return value;
    const from = tr.newDoc.lineAt(tr.changes.mapPos(value.from, 1)).from;
    return { from, at: Math.max(from, tr.changes.mapPos(value.at, 1)) };
  },
  empty: null,
  moved: () => null,
  provide: (own) => [nestedCursor.from(own), cellHistory],
});

const active = new WeakMap<EditorView, HTMLElement>();
const backs = new WeakMap<HTMLElement, () => void>();
export function heldElement(view: EditorView): HTMLElement | null {
  const dom = active.get(view);
  return view.state.field(held, false) && dom && view.contentDOM.contains(dom) ? dom : null;
}

const endFocus = new WeakMap<HTMLElement, () => void>();
export function unbindFocus(dom: HTMLElement) {
  endFocus.get(dom)?.();
}
export function bindFocus(view: EditorView, dom: HTMLElement, placeOf: () => Held, back: () => void): void {
  backs.set(dom, back);
  endFocus.set(
    dom,
    on(view, dom, "focusin", () => {
      if (composing(view)) return;
      active.set(view, dom);
      const place = placeOf();
      const before = view.state.field(held, false);
      const { main, ranges } = view.state.selection;
      const aligned = before?.from === place.from && main.empty && ranges.length === 1 && main.head === place.from;
      if (aligned && before.at === place.at) return;
      view.dispatch({
        selection: aligned ? undefined : { anchor: place.from },
        effects: hold.of(place),
      });
    }),
  );
}

export function remember(view: EditorView, dom: HTMLElement) {
  active.set(view, dom);
}

export const holding: Extension = [
  held,
  plugin((view) => {
    // A state swap may leave the content DOM focused without a new focus event.
    const restore = () => {
      const dom = heldElement(view);
      if (dom)
        soon(view, () => {
          if (view.hasFocus && dom === heldElement(view) && !composing(view)) backs.get(dom)?.();
        });
    };
    const off = on(view, view.contentDOM, "focus", restore);
    soon(view, restore);
    return {
      update({ state }) {
        if (!state.field(held, false)) active.delete(view);
      },
      destroy() {
        off();
        active.delete(view);
      },
    };
  }),
];
