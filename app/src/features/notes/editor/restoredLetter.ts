import { quiet } from "../../documents/composition";
import type { PlacedLetter, SeenPlace } from "../viewPlace";
import { drawnAt, hiddenAt } from "./blocks";
import { on, plugin } from "./guard";
import { held } from "./held";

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
  const release = () => {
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
    if (!put) return;
    const top = scrollDOM.scrollTop;
    if (top === put.scroll) return;
    // The browser can clamp the old offset before CodeMirror measures a shrinking widget.
    // A scroll to an already reachable bottom still ends restoration.
    if (top > put.scroll || put.letter.place.pos !== view.state.selection.main.head) return release();
    const { scrollHeight, clientHeight } = scrollDOM;
    if (!clientHeight || top !== scrollHeight - clientHeight) return release();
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
  const distance = ({ pos, y }: SeenPlace) => {
    const fold = hiddenAt(view.state, pos);
    if ((fold && fold.from < pos) || view.state.field(held, false) || drawnAt(view.state, pos)) return;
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
    keep(letter: PlacedLetter, focus: boolean) {
      put = { letter, scroll: scrollDOM.scrollTop, focusing: focus && !view.hasFocus };
    },
    update(update) {
      if (!put) return;
      if (update.docChanged || update.selectionSet || update.transactions.some((tr) => tr.scrollIntoView))
        return release();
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
