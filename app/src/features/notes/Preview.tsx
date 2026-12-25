import { useKeptScroll } from "../../workbench/kept";
import type { Target } from "../../workbench/target";
import { useDocuments } from "../documents/store";
import type { DatabaseSlot } from "./database/slot";
import { noteKey } from "./notePaths";
import { RenderedPreview } from "./RenderedPreview";
import { useNoteLinks } from "./useNoteLinks";
import { useRendering } from "./useRendering";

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
  const { follow, choice } = useNoteLinks(path, onOpenNote, onOpenTarget);
  if (!docId) return null;
  return (
    <>
      <RenderedPreview
        database={database}
        besideEditor={besideEditor}
        callouts
        result={drawing?.rendered}
        error={error}
        locked={locked}
        onNoteLink={follow}
        onTask={onTask}
        scrollRef={scroll}
      />
      {choice}
    </>
  );
}
