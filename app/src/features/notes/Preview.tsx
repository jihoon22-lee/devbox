import { useLayoutEffect, useMemo, useRef } from "react";
import { useKeptRef, useKeptScroll } from "../../workbench/kept";
import type { Target } from "../../workbench/target";
import { useDocuments } from "../documents/store";
import type { DatabaseSlot } from "./database/slot";
import { noteKey } from "./notePaths";
import { RenderedPreview } from "./RenderedPreview";
import type { ReadBlock } from "./readMarks";
import { sections } from "./readSections";
import { useNoteLinks } from "./useNoteLinks";
import { useRendering } from "./useRendering";
import { type KeptPlace, linesOf, placeNow, readPreviewPlace, showPlace } from "./viewPlace";

type PreviewPlace = KeptPlace | { docId: string; scrollTop: number };

/** Rendered Markdown of the current buffer, beside its editor. Links never navigate the app window: `useNoteLinks` follows them. */
export function Preview({
  path,
  database,
  besideEditor,
  onOpenNote,
  onOpenTarget,
}: {
  path: string;
  database?: DatabaseSlot;
  besideEditor?: boolean;
  onOpenNote(path: string, show?: "behind"): void;
  onOpenTarget?(target: Target, show?: "behind"): void;
}) {
  const docId = useDocuments((docs) => docs.find(noteKey(path))?.id);
  const { drawing, error, locked, onTask } = useRendering(path, docId);
  const scroll = useKeptScroll("preview");
  // A redraw can change between estimated section heights and a full page.
  // Remember the source paragraph on both sides of that transition.
  const windowed = useMemo(() => drawing && !!sections(drawing.rendered), [drawing]);
  // Sections exclude database blocks. Changing the editor next to them
  // must not reinstall the same preview or reset its measured heights.
  const slot = windowed ? undefined : database;
  const viewport = useRef<HTMLElement>(null);
  const blocks = useRef<ReadBlock[]>([]);
  const kept = useKeptRef<PreviewPlace | undefined>("preview-place", undefined);
  useLayoutEffect(() => {
    const node = viewport.current;
    if (!drawing || !node) {
      blocks.current = [];
      if (drawing) kept.current = undefined;
      return;
    }
    // Some renderings have no source marks. Only a pixel offset is available then.
    if (!blocks.current.length) {
      kept.current = undefined;
      return scroll(node);
    }
    return () => {
      if (!node.clientHeight) return;
      const { docId, text } = drawing;
      const { scrollTop } = node;
      if (!scrollTop) {
        kept.current = undefined;
        return;
      }
      const place = readPreviewPlace(node, blocks.current, linesOf(text, docId));
      kept.current = place ? { docId, text, place } : { docId, scrollTop };
    };
  }, [drawing, kept, scroll]);
  const drawn = (marks: ReadBlock[], prepare?: (at: number) => void) => {
    blocks.current = marks;
    const node = viewport.current;
    if (!node || !drawing) return;
    const saved = kept.current;
    kept.current = undefined;
    if (!saved || saved.docId !== drawing.docId) return;
    if ("scrollTop" in saved) {
      // The sections have no height until the first window is prepared.
      prepare?.(0);
      node.scrollTop = saved.scrollTop;
      return;
    }
    if (!marks.length) return;
    const place = placeNow(saved, drawing.docId, drawing.text);
    if (!place) return;
    prepare?.(place.pos);
    showPlace(node, marks, linesOf(drawing.text, drawing.docId), place);
  };
  const { follow, choice } = useNoteLinks(path, onOpenNote, onOpenTarget);
  if (!docId) return null;
  return (
    <>
      <RenderedPreview
        database={slot}
        besideEditor={slot && besideEditor}
        callouts
        result={drawing?.rendered}
        checked={drawing?.checked}
        error={error}
        locked={locked}
        onNoteLink={follow}
        onTask={onTask}
        onDrawn={drawn}
        scrollRef={viewport}
      />
      {choice}
    </>
  );
}
