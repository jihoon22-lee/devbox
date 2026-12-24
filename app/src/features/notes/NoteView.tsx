import { ExternalLink, Link2, SquareSplitHorizontal, Star } from "lucide-react";
import { useMemo, useRef } from "react";
import { Button, EmptyState, IconButton, SplitPane } from "../../ui";
import { useKept } from "../../workbench/kept";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { useOpenDocument } from "../documents/useOpenDocument";
import { setFavorite } from "./actions";
import { Backlinks } from "./Backlinks";
import { CompareView } from "./CompareView";
import { InsertSummary } from "./InsertSummary";
import { NoteEditor } from "./NoteEditor";
import { NoteTaskButton } from "./NoteTaskButton";
import { useVaultNotes } from "./noteMemory";
import { noteKey, stem } from "./notePaths";
import s from "./notes.module.css";
import { openNotePopout } from "./openNoteWindow";
import { Preview } from "./Preview";
import { OpenError, ReadOnlyBar, SaveError } from "./ReadOnlyBar";
import { RecoveryView } from "./RecoveryView";
import { SaveStatus } from "./SaveStatus";
import { useNoteTree } from "./useNoteTree";

/** What the user chose last: a new pane starts with it, so a preview stays on while going through notes. */
const last = { preview: false, ratio: 0.5, backlinks: true };
const NOTE = { kind: "note" } as const;

/** A value of this pane that the next new pane starts with. A popout starts with `alone` every time. */
function useChoice<K extends keyof typeof last>(name: K, popout: boolean, alone: (typeof last)[K]) {
  const [value, set] = useKept<(typeof last)[K]>(name, () => (popout ? alone : last[name]));
  const choose = (next: (typeof last)[K]) => {
    if (!popout) last[name] = next;
    set(next);
  };
  return [value, choose] as const;
}

/**
 * One open note: header with the save state, the read-only / conflict / recovery panels, and the
 * editor with an optional preview split and the backlinks panel. The editor stays mounted while
 * the panels come and go, so every note keeps its own undo history.
 */
export function NoteView({
  path,
  popout = false,
  onOpen,
  onClose,
}: {
  path: string;
  popout?: boolean;
  onOpen(path: string, show?: "behind"): void;
  /** Closes the pane. A popout has none. */
  onClose?: () => void;
}) {
  const host = useRef<HTMLElement>(null);
  const key = useMemo(() => noteKey(path), [path]);
  const tree = useNoteTree();
  const candidates = useMemo(() => (tree.data?.items ?? []).filter((item) => !item.dir), [tree.data]);
  const title = candidates.find((item) => item.path === path)?.title.trim() || stem(path);
  const text = useDocuments((st) => Object.values(st.docs).find((d) => keyId(d.key) === keyId(key))?.text);
  const [preview, setPreview] = useChoice("preview", popout, false);
  const [ratio, setRatio] = useChoice("ratio", popout, 0.5);
  const [backlinks, setBacklinks] = useChoice("backlinks", popout, false);
  const { missing, check } = useOpenDocument(key, NOTE);
  const { vault, favorites } = useVaultNotes();
  const favorite = favorites.includes(path);
  if (missing)
    return (
      <EmptyState
        title="노트를 찾을 수 없습니다"
        action={
          <>
            <Button onClick={check}>다시 확인</Button>
            {onClose && <Button onClick={onClose}>닫기</Button>}
          </>
        }
      />
    );
  return (
    <article ref={host} className={s.note} aria-label={`노트 ${title}`}>
      <header className={s.noteHeader}>
        <h2 title={path}>{title}</h2>
        <SaveStatus docKey={key} />
        <InsertSummary onOpen={onOpen} />
        <NoteTaskButton host={host} text={text} />
        <span className={s.spacer} />
        {!popout && (
          <IconButton
            label="즐겨찾기"
            pressed={favorite}
            disabled={!vault}
            icon={<Star size={16} fill={favorite ? "currentColor" : "none"} />}
            onClick={() => vault && setFavorite(vault, path, !favorite)}
          />
        )}
        <IconButton
          label="미리보기 분할"
          pressed={preview}
          icon={<SquareSplitHorizontal size={16} />}
          onClick={() => setPreview(!preview)}
        />
        <IconButton
          label="백링크"
          pressed={backlinks}
          icon={<Link2 size={16} />}
          onClick={() => setBacklinks(!backlinks)}
        />
        {!popout && (
          <IconButton
            label="새 창으로 열기"
            icon={<ExternalLink size={16} />}
            onClick={() => void openNotePopout(path)}
          />
        )}
      </header>
      <OpenError docKey={key} onClose={onClose} />
      <ReadOnlyBar docKey={key} />
      <SaveError docKey={key} />
      <CompareView docKey={key} />
      <RecoveryView docKey={key} />
      <div className={s.workspace} data-preview={preview ? "on" : "off"}>
        <SplitPane
          dir="row"
          ratio={preview ? ratio : 1}
          min={preview ? 0.15 : 0}
          onRatio={setRatio}
          label="미리보기 너비"
        >
          <NoteEditor path={path} candidates={candidates} />
          {preview && text !== undefined ? <Preview path={path} text={text} onOpenNote={onOpen} /> : null}
        </SplitPane>
        {backlinks && <Backlinks path={path} onOpen={onOpen} />}
      </div>
    </article>
  );
}
