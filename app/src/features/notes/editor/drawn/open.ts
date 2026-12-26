import { Decoration, type EditorView } from "@codemirror/view";
import { whenQuiet } from "../../../documents/composition";
import { on, type SafeWidget } from "../guard";

export function show(widget: SafeWidget, from: number, to: number, open: boolean) {
  return open
    ? Decoration.widget({ block: true, side: 1, widget }).range(to)
    : Decoration.replace({ block: true, widget }).range(from, to);
}

/** Resolve the position on click. Edits above the block may have moved it. */
export function opens(view: EditorView, dom: HTMLElement, anchor: (pos: number) => number) {
  return [
    on(view, dom, "mousedown", (e) => e.preventDefault()),
    on(view, dom, "click", () => {
      if (view.state.readOnly) return;
      whenQuiet(view, () => {
        if (view.state.readOnly || !view.contentDOM.contains(dom)) return;
        const at = anchor(view.posAtDOM(dom));
        view.focus();
        view.dispatch({ selection: { anchor: at }, scrollIntoView: true, userEvent: "select" });
      });
    }),
  ];
}

/** CodeMirror anchors the top line. A drawing between it and the visible cursor can still move the cursor. */
export function keepCursor(view: EditorView, dom: HTMLElement, paint: () => void) {
  const { scrollDOM, state } = view;
  const { head } = state.selection.main;
  if (!scrollDOM.clientHeight || view.posAtDOM(dom) >= head) return paint();
  const box = scrollDOM.getBoundingClientRect();
  const before = view.coordsAtPos(head);
  paint();
  if (!before || before.top < box.top || before.bottom > box.bottom) return;
  // Read after CodeMirror has measured the new block and applied its own scroll correction.
  const after = view.coordsAtPos(head);
  if (after) scrollDOM.scrollTop += (after.top - before.top) / view.scaleY;
}
