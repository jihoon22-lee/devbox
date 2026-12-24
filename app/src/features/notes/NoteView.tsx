import { ExternalLink, Link2, ListTree, SquareSplitHorizontal, Star } from "lucide-react";
import { useMemo, useRef } from "react";
import { Button, EmptyState, IconButton, SplitPane } from "../../ui";
import { useNarrow } from "../../ui/useNarrow";
import { useKept } from "../../workbench/kept";
import { useOpenDocument } from "../documents/useOpenDocument";
import { setFavorite } from "./actions";
import { CompareView } from "./CompareView";
import { InsertSummary } from "./InsertSummary";
import { NoteEditor } from "./NoteEditor";
import { NoteTaskButton } from "./NoteTaskButton";
import { useVaultNotes } from "./noteMemory";
import { noteKey, stem } from "./notePaths";
import s from "./notes.module.css";
import { openNotePopout } from "./openNoteWindow";
import { PathLine } from "./PathLine";
import { Preview } from "./Preview";
import { OpenError, ReadOnlyBar, SaveError } from "./ReadOnlyBar";
import { RecoveryView } from "./RecoveryView";
import { SaveStatus } from "./SaveStatus";
import { SidePanel } from "./SidePanel";
import { useSubPage } from "./SubPageDialog";
import { useNoteTree } from "./useNoteTree";
import type { WikiCandidate } from "./wikiComplete";

/** What the user chose last: a new pane starts with it, so a preview stays on while going through notes. */
const last = { preview: false, ratio: 0.5, outline: true, backlinks: true };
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

/** The editor, its preview split and the side panel, which goes under the editor in a narrow pane. */
function NoteBody({
  path,
  candidates,
  preview,
  ratio,
  onRatio,
  outline,
  backlinks,
  onOpen,
}: {
  path: string;
  candidates: WikiCandidate[];
  preview: boolean;
  ratio: number;
  onRatio(ratio: number): void;
  outline: boolean;
  backlinks: boolean;
  onOpen(path: string, show?: "behind"): void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const narrow = useNarrow(box, 640);
  return (
    <div ref={box} className={s.workspace} data-preview={preview ? "on" : "off"} data-narrow={narrow || undefined}>
      <SplitPane dir="row" ratio={preview ? ratio : 1} min={preview ? 0.15 : 0} onRatio={onRatio} label="미리보기 너비">
        <NoteEditor path={path} candidates={candidates} />
        {/* Its own for each note: a popout must not keep showing the former one. */}
        {preview ? <Preview key={path} path={path} onOpenNote={onOpen} /> : null}
      </SplitPane>
      {(outline || backlinks) && (
        <SidePanel path={path} outline={outline} backlinks={backlinks} narrow={narrow} onOpen={onOpen} />
      )}
    </div>
  );
}

/**
 * One open note: header with the save state, the read-only / conflict / recovery panels, and the
 * editor with an optional preview split and the side panel. The editor stays mounted while the
 * panels come and go, so every note keeps its own undo history. The text is read by what uses it:
 * a key typed does not draw this view again.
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
  const [preview, setPreview] = useChoice("preview", popout, false);
  const [ratio, setRatio] = useChoice("ratio", popout, 0.5);
  const [outline, setOutline] = useChoice("outline", popout, false);
  const [backlinks, setBacklinks] = useChoice("backlinks", popout, false);
  const { missing, check } = useOpenDocument(key, NOTE);
  const { vault, favorites } = useVaultNotes();
  const favorite = favorites.includes(path);
  const subPage = useSubPage(path, popout, onOpen);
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
        <NoteTaskButton host={host} path={path} />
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
        <IconButton label="목차" pressed={outline} icon={<ListTree size={16} />} onClick={() => setOutline(!outline)} />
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
      <PathLine
        key={`${path}\n${title}`}
        path={path}
        title={title}
        notes={candidates}
        popout={popout}
        onOpen={onOpen}
        locked={subPage.locked}
        onSubPage={subPage.ask}
      />
      {subPage.banner}
      {subPage.dialog}
      <OpenError docKey={key} onClose={onClose} />
      <ReadOnlyBar docKey={key} />
      <SaveError docKey={key} />
      <CompareView docKey={key} />
      <RecoveryView docKey={key} />
      <NoteBody
        path={path}
        candidates={candidates}
        preview={preview}
        ratio={ratio}
        onRatio={setRatio}
        outline={outline}
        backlinks={backlinks}
        onOpen={onOpen}
      />
    </article>
  );
}
