import { EditorSelection, type SelectionRange } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { quiet } from "../../documents/composition";
import type { PlacedLetter, SeenPlace } from "../viewPlace";
import { drawnAt, hiddenAt } from "./blocks";
import { on, plugin } from "./guard";
import { held } from "./held";

// Only the exact range that CodeMirror takes for this transition may correct a missed first scroll.
const sources = new WeakMap<SelectionRange, (current: EditorView) => SeenPlace | undefined>();
export function sourceCursor(view: EditorView, place: SeenPlace): number | SelectionRange {
  const { doc, selection } = view.state;
  if (selection.ranges.length !== 1 || !selection.main.empty || selection.main.head !== place.pos) return place.pos;
  const target = EditorSelection.cursor(place.pos);
  sources.set(target, (current) =>
    current === view && current.state.doc === doc && current.state.selection === selection ? place : undefined,
  );
  // An effect that was deferred or dropped cannot authorize a later correction.
  queueMicrotask(() => sources.delete(target));
  return target;
}

interface Placement {
  letter: PlacedLetter;
  scroll: number;
  focusing: boolean;
  retried?: boolean;
  check?: "pending" | "stationary";
}

/** A late parse can change both the blocks above the viewport and the inset of a heading inside its line. */
export const restoredLetter = plugin((view) => {
  const { scrollDOM } = view;
  let measuring = false;
  let put: Placement | undefined;
  let initial: { range: SelectionRange; scroll?: number } | undefined;
  const release = () => {
    if (initial) sources.delete(initial.range);
    initial = undefined;
    put = undefined;
  };
  for (const type of ["wheel", "touchstart", "pointerdown", "keydown", "compositionstart", "focusout"])
    on(view, view.dom, type, release, { capture: true, passive: true });
  on(
    view,
    view.dom,
    "focusin",
    (event) => {
      // The change of view itself focuses the content immediately after placing it.
      if (put?.focusing && event.target === view.contentDOM) put.focusing = false;
      else release();
    },
    true,
  );
  const moved = () => {
    if (initial && initial.scroll !== scrollDOM.scrollTop) return release();
    if (!put) return;
    const top = scrollDOM.scrollTop;
    if (top === put.scroll) return;
    // The browser can clamp the old offset before CodeMirror measures a shrinking widget.
    // A scroll to an already reachable bottom still ends restoration.
    if (top > put.scroll || put.letter.place.pos !== view.state.selection.main.head) return release();
    const { scrollHeight, clientHeight } = scrollDOM;
    const bottom = scrollHeight - clientHeight;
    if (!clientHeight || Math.abs(top - bottom) >= 1) return release();
    if (top !== bottom) {
      // DOM heights round at fractional zoom. A one-pixel scroll can fall inside that error.
      const inset = Math.max(0, scrollDOM.offsetHeight - clientHeight) * view.scaleY;
      const edge = scrollDOM.getBoundingClientRect().bottom - inset;
      if (Math.abs(view.contentDOM.getBoundingClientRect().bottom - edge) >= 0.5) return release();
    }
    put.scroll = top;
  };
  on(view, scrollDOM, "scroll", moved);
  // During a resize CodeMirror can move the scroll offset to keep the first line in place.
  // Check for a user scroll in its read phase, before that correction can hide or mimic one.
  const beforeAnchor = {
    read() {
      if (put?.check !== "pending") return;
      moved();
      if (put) put.check = "stationary";
    },
  };
  const covered = (pos: number) => {
    const fold = hiddenAt(view.state, pos);
    return (fold && fold.from < pos) || view.state.field(held, false) || drawnAt(view.state, pos);
  };
  const distance = ({ pos, y }: SeenPlace) => {
    if (covered(pos)) return;
    const letter = view.coordsAtPos(pos);
    return letter ? letter.top - scrollDOM.getBoundingClientRect().top - y : null;
  };
  const onScreen = (pos: number) => {
    if (pos < view.viewport.from || pos > view.viewport.to) return false;
    const box = scrollDOM.getBoundingClientRect();
    const block = view.lineBlockAt(pos);
    const top = block.top + view.documentTop;
    return block.height > 0 && top < box.bottom && top + block.height > box.top;
  };
  const align = (delta: number | null | undefined) => {
    if (!put || delta === undefined || delta === null) return release();
    const before = scrollDOM.scrollTop;
    const scale = view.scaleY;
    if (Math.abs(delta) > 1) scrollDOM.scrollTop = before + delta / scale;
    put.scroll = scrollDOM.scrollTop;
    // Another view may ask for this place between resizes, while still at a scroll limit.
    put.letter.seen = put.letter.place.y + delta - (put.scroll - before) * scale;
  };
  return {
    release,
    destroy: release,
    scrollTo(range: SelectionRange) {
      release();
      if (!sources.has(range)) return;
      initial = { range };
      // EditorHost flushes the effect synchronously. Record the result before control returns to the user.
      view.requestMeasure({
        read() {
          if (initial?.range === range) initial.scroll = scrollDOM.scrollTop;
        },
      });
    },
    keep(letter: PlacedLetter, focus: boolean, miss?: number) {
      const scroll = scrollDOM.scrollTop;
      const applied = initial && initial.scroll === scroll && sources.get(initial.range)?.(view) === letter.place;
      release();
      if (miss !== undefined && (!applied || !quiet(view) || covered(letter.place.pos))) return;
      put = { letter, scroll, focusing: focus && !view.hasFocus };
      // A rounded scroller height can leave a long zoomed jump several pixels short.
      if (miss !== undefined) align(miss);
    },
    update(update) {
      if (!put && !initial) return;
      if (update.docChanged || update.selectionSet || update.transactions.some((tr) => tr.scrollIntoView))
        return release();
      if (!put) return;
      // One check even if CodeMirror needs several passes to stabilize the viewport.
      if (
        !measuring &&
        !put.check &&
        update.heightChanged &&
        !update.transactions.length &&
        put.letter.place.pos === update.state.selection.main.head
      ) {
        put.check = "pending";
        view.requestMeasure(beforeAnchor);
      }
    },
    afterLayout(parsed: boolean, heightChanged: boolean) {
      if (measuring || (!put && !heightChanged)) return;
      // A database or picture can grow between the top line and the restored cursor
      // without a new parse. A borrowed reading position has no cursor to follow.
      if (!parsed && put?.letter.place.pos !== view.state.selection.main.head) return;
      if (!quiet(view) || !scrollDOM.clientHeight) return release();
      // A parse still has its measurement ahead. A resize has already applied the native correction.
      if (parsed) moved();
      else {
        if (put?.check !== "stationary") return release();
        put.check = undefined;
      }
      // Reading a pending layout can itself report a height change to this listener.
      let delta: number | null | undefined;
      measuring = true;
      try {
        if (parsed) view.lineBlockAtHeight(0);
        if (!put) return;
        delta = distance(put.letter.place);
      } finally {
        measuring = false;
      }
      if (!parsed && delta === null) {
        put.scroll = scrollDOM.scrollTop;
        return;
      }
      if (delta !== null || put.retried) return align(delta);
      // A stable viewport can still lack text coordinates until the next parse.
      // Only wait for that update if the line is on screen. Never queue a second read.
      const pending = put;
      pending.scroll = scrollDOM.scrollTop;
      view.requestMeasure({
        key: pending,
        read() {
          if (put !== pending || !quiet(view) || !scrollDOM.clientHeight) return;
          moved();
          if (put !== pending) return;
          const delta = distance(pending.letter.place);
          if (delta !== null || onScreen(pending.letter.place.pos)) return delta;
        },
        write(delta) {
          if (put !== pending) return;
          if (delta === null) pending.retried = true;
          else align(delta);
        },
      });
    },
  };
});
