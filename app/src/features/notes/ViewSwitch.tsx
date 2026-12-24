import { Button } from "../../ui";
import s from "./notes.module.css";
import { NOTE_MODES, type NoteMode } from "./noteViews";

const VIEW_NAMES: Record<NoteMode, string> = { edit: "편집", source: "원문", read: "읽기" };

/** The three ways to see a note. Arrow keys move nothing: a view changes when its button is pressed. */
export function ViewSwitch({
  mode,
  off,
  onChoose,
}: {
  mode: NoteMode;
  /** Why a view cannot be chosen now. */
  off(mode: NoteMode): string | undefined;
  onChoose(mode: NoteMode): void;
}) {
  return (
    <div role="group" aria-label="노트 보기" className={s.viewSwitch}>
      {NOTE_MODES.map((name) => {
        const why = off(name);
        return (
          <Button
            key={name}
            size="sm"
            variant="ghost"
            aria-pressed={name === mode}
            disabled={why !== undefined}
            title={why}
            onClick={() => onChoose(name)}
          >
            {VIEW_NAMES[name]}
          </Button>
        );
      })}
    </div>
  );
}
