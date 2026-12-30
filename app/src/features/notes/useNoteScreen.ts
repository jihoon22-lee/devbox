import type { StateEffect } from "@codemirror/state";
import { useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useKeptRef } from "../../workbench/kept";
import { usePane } from "../../workbench/pane";
import { whenQuiet } from "../documents/composition";
import { activeEditors } from "../documents/editorStates";
import { editorText } from "../documents/editorText";
import { useDocuments } from "../documents/store";
import { cellPlace } from "./editor/table/keys";
import type { NoteMode } from "./noteViews";
import type { Reader } from "./ReadView";
import { useRendering } from "./useRendering";
import { editorPlace, type KeptPlace, keepPlace, placeEffect, placeNow, type SeenPlace } from "./viewPlace";

interface Screen {
  docId?: string;
  path: string;
  mode: NoteMode;
  /** How this view came after another one. */
  change?: { place?: SeenPlace; effect?: StateEffect<unknown>; focus: boolean };
}

/**
 * What is on the screen of a note, and the way to the view that is `wanted`. The place is read while the
 * former view is still seen and given to the next one with the same commit, before the browser paints it.
 * Nothing changes in the middle of a composition: the letter would be lost.
 */
export function useNoteScreen(path: string, docId: string | undefined, wanted: NoteMode, failed: boolean) {
  const [screen, setScreen] = useState<Screen>({ docId, path, mode: wanted });
  // Another note begins in its own view. While a popout is told a new name there is no document at the old one.
  const same = docId ? docId === screen.docId : path === screen.path;
  if (!same) setScreen({ docId, path, mode: wanted });
  else if (path !== screen.path) setScreen({ ...screen, path });

  const reading = screen.mode === "read";
  const rendering = useRendering(path, screen.docId, { on: reading || wanted === "read", now: true });
  const ready = !!rendering.drawing || rendering.error !== undefined;
  const kept = useKeptRef<KeptPlace | undefined>("read-place", undefined);
  const reader = useRef<Reader>(null);
  const area = useRef<HTMLDivElement>(null);
  const { holdsFocus } = usePane();
  const shown = screen.docId;
  const { mode, change } = screen;

  useLayoutEffect(() => {
    if (!docId || docId !== shown || wanted === mode) return;
    const view = activeEditors.get(docId);
    const turn = (place?: SeenPlace) =>
      setScreen({
        docId,
        path,
        mode: wanted,
        change: {
          place,
          // The reader uses kept.current. A hidden editor cannot measure a scroll target.
          effect: place && wanted !== "read" ? placeEffect(place, mode === "source" ? view : undefined) : undefined,
          // A failure takes the focus from nobody.
          focus: !!area.current?.contains(document.activeElement) || (!failed && holdsFocus()),
        },
      });
    if (mode === "read") {
      reader.current?.keep();
      return turn(placeNow(kept.current, docId, useDocuments.getState().docs[docId]?.text ?? ""));
    }
    if (!view) return turn();
    const leave = () => {
      const place = editorPlace(view);
      if (wanted === "read") kept.current = { docId, text: editorText(view.state), place };
      return place;
    };
    // The editor stays until there is something to read. The place is for a tab that is left meanwhile.
    if (wanted === "read" && !ready) return void leave();
    let now = true;
    const cancel = whenQuiet(view, () => {
      const place = leave();
      if (cellPlace(view)) view.dispatch({ selection: { anchor: place.pos }, userEvent: "select.place" });
      // At once: the next composition must not begin before the change is on the screen.
      if (now) turn(place);
      else flushSync(() => turn(place));
    });
    now = false;
    return cancel;
  }, [docId, shown, path, mode, wanted, ready, failed, kept, holdsFocus]);

  useLayoutEffect(() => {
    if (!change) return;
    const view = shown && mode !== "read" ? activeEditors.get(shown) : undefined;
    if (view && change.place) keepPlace(view, change.place, change.focus);
    if (!change.focus) return;
    if (mode === "read") reader.current?.focus();
    else view?.focus();
  }, [change, mode, shown]);

  return { docId: shown, mode, reading, place: change?.effect, rendering, kept, reader, area };
}
