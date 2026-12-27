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
import { type KeptPlace, linesOf, placeNow, readPlace, showPlace } from "./viewPlace";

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
  // Each new rendering starts with estimated section heights. A pixel offset
  // from the old page no longer identifies the paragraph beside the editor.
  const windowed = useMemo(() => drawing && !!sections(drawing.rendered), [drawing]);
  // Sections exclude database blocks. Changing the editor next to them
  // must not reinstall the same preview or reset its measured heights.
  const slot = windowed ? undefined : database;
  const viewport = useRef<HTMLElement>(null);
  const blocks = useRef<ReadBlock[]>([]);
  const kept = useKeptRef<KeptPlace | undefined>("preview-place", undefined);
  useLayoutEffect(() => {
    const node = viewport.current;
    if (!drawing || !node) {
      blocks.current = [];
      if (drawing) kept.current = undefined;
      return;
    }
    return () => {
      if (!node.clientHeight) return;
      const { docId, text } = drawing;
      kept.current = node.scrollTop
        ? { docId, text, place: readPlace(node, blocks.current, linesOf(text)) }
        : undefined;
    };
  }, [drawing, kept]);
  const drawn = (marks: ReadBlock[], prepare?: (at: number) => void) => {
    blocks.current = marks;
    const node = viewport.current;
    if (!node || !drawing || !prepare) return;
    const place = placeNow(kept.current, drawing.docId, drawing.text);
    if (!place) return;
    prepare(place.pos);
    showPlace(node, marks, linesOf(drawing.text), place);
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
        onDrawn={windowed ? drawn : undefined}
        scrollRef={windowed ? viewport : drawing ? scroll : undefined}
      />
      {choice}
    </>
  );
}
