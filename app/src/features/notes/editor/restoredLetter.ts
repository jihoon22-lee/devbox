import { quiet } from "../../documents/composition";
import type { SeenPlace } from "../viewPlace";
import { drawnAt, hiddenAt } from "./blocks";
import { on, plugin } from "./guard";
import { held } from "./held";

/** A late parse can change both the blocks above the viewport and the inset of a heading inside its line. */
export const restoredLetter = plugin((view) => {
  const { scrollDOM } = view;
  let measuring = false;
  let put: { place: SeenPlace; scroll: number; focusing: boolean; retried?: boolean } | undefined;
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
    if (put && put.scroll !== scrollDOM.scrollTop) release();
  };
  on(view, scrollDOM, "scroll", moved);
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
    if (Math.abs(delta) > 1) scrollDOM.scrollTop += delta / view.scaleY;
    put.scroll = scrollDOM.scrollTop;
  };
  return {
    release,
    destroy: release,
    keep(place: SeenPlace, focus: boolean) {
      put = { place, scroll: scrollDOM.scrollTop, focusing: focus && !view.hasFocus };
    },
    update(update) {
      if (update.docChanged || update.selectionSet || update.transactions.some((tr) => tr.scrollIntoView)) release();
    },
    afterLayout(parsed: boolean, heightChanged: boolean) {
      if (measuring || (!put && !heightChanged)) return;
      // A database or picture can grow between the top line and the restored cursor
      // without a new parse. A borrowed reading position has no cursor to follow.
      if (!parsed && put?.place.pos !== view.state.selection.main.head) return;
      if (!quiet(view) || !scrollDOM.clientHeight) return release();
      // Check for a scroll even before its event arrives. CodeMirror itself can then
      // move the scroll position by thousands of pixels to keep its block in place.
      moved();
      if (!parsed && !put) return;
      // Reading a pending layout can itself report a height change to this listener.
      let delta: number | null | undefined;
      measuring = true;
      try {
        if (parsed) view.lineBlockAtHeight(0);
        if (!put) return;
        delta = distance(put.place);
      } finally {
        measuring = false;
      }
      if (!parsed && delta === null) return;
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
          const delta = distance(pending.place);
          if (delta !== null || onScreen(pending.place.pos)) return delta;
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
