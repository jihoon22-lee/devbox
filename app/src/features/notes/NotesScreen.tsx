import { openTarget } from "../../workbench/open";
import { NotesList } from "./NotesList";
import { noteTarget } from "./notePaths";
import s from "./notes.module.css";
import { RenameReport } from "./RenameReport";
import { useRenameReport } from "./renameReportStore";

/** What `/notes` draws: the list beside the one body, under the result of a rename when there is one. */
export function NotesScreen() {
  const opId = useRenameReport((state) => state.opId);
  const dismiss = useRenameReport((state) => state.dismiss);
  return (
    <div className={s.route}>
      {opId && (
        <RenameReport
          opId={opId}
          onOpen={(path) => void openTarget(noteTarget(path), { place: "preview" })}
          onDismiss={dismiss}
        />
      )}
      <NotesList />
    </div>
  );
}
