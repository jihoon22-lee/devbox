import { ExternalLink, Link2, ListTree, MoveHorizontal, SquareSplitHorizontal, Star } from "lucide-react";
import { useMemo, useRef } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Banner, Button, EmptyState, IconButton } from "../../ui";
import { deferredScreen } from "../../ui/deferredScreen";
import { useKept } from "../../workbench/kept";
import { requestFocus } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import type { Target } from "../../workbench/target";
import { useOpenDocument } from "../documents/useOpenDocument";
import { setFavorite } from "./actions";
import { CompareView } from "./CompareView";
import { InsertSummary } from "./InsertSummary";
import { useLinkRelated } from "./LinkRelatedDialog";
import { NoteTaskButton } from "./NoteTaskButton";
import { useVaultNotes } from "./noteMemory";
import { EDIT_FAILED, useNoteMode, whyNotView } from "./noteMode";
import { noteKey, stem } from "./notePaths";
import { useForgetFailedPlace } from "./notePlace";
import { WAIT_FOR_EDITOR } from "./noteRequest";
import s from "./notes.module.css";
import { type NoteMode, useNoteViews } from "./noteViews";
import { openNotePopout } from "./openNoteWindow";
import { PathLine } from "./PathLine";
import { OpenError, ReadOnlyBar, SaveError } from "./ReadOnlyBar";
import { RecoveryView } from "./RecoveryView";
import { SaveStatus } from "./SaveStatus";
import { useSubPage } from "./SubPageDialog";
import { useNoteTree } from "./useNoteTree";
import { ViewSwitch } from "./ViewSwitch";

const NoteBody = deferredScreen("노트", async () => (await import("./NoteBody")).NoteBody);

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

/**
 * One open note: header with the save state and the views, the read-only / conflict / recovery panels,
 * and the note itself. The editor stays mounted while the panels come and go, so every note keeps its
 * own undo history. The text is read by what uses it: a key typed does not draw this view again.
 */
export function NoteView({
  path,
  popout = false,
  onOpen,
  onOpenTarget,
  onClose,
}: {
  path: string;
  popout?: boolean;
  onOpen(path: string, show?: "behind"): void;
  /** Opens what a `devbox:` link names. A popout has none. */
  onOpenTarget?(target: Target, show?: "behind"): void;
  /** Closes the pane. A popout has none. */
  onClose?: () => void;
}) {
  const selected = useRef<() => string>(null);
  const key = useMemo(() => noteKey(path), [path]);
  const tree = useNoteTree();
  const candidates = useMemo(() => (tree.data?.items ?? []).filter((item) => !item.dir), [tree.data]);
  const title = candidates.find((item) => item.path === path)?.title.trim() || stem(path);
  const [preview, setPreview] = useChoice("preview", popout, false);
  const [ratio, setRatio] = useChoice("ratio", popout, 0.5);
  const [outline, setOutline] = useChoice("outline", popout, false);
  const [backlinks, setBacklinks] = useChoice("backlinks", popout, false);
  const { missing, check } = useOpenDocument(key, NOTE);
  useForgetFailedPlace(path, missing);
  const { vault, favorites } = useVaultNotes();
  const favorite = favorites.includes(path);
  const subPage = useSubPage(path, popout, onOpen);
  const related = useLinkRelated(path);
  // The body starts the import. The header only observes it so its link buttons wait for the editor.
  const { View: body } = NoteBody.useScreen(false);
  const { mode, failed } = useNoteMode(path);
  const wide = useNoteViews((views) => views.wide);
  const online = useRpcSession().state === "ready";
  const { key: pane } = usePane();
  const choose = (next: NoteMode) => {
    useNoteViews.getState().choose(path, next);
    if (pane) requestFocus(pane);
  };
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
    <article className={s.note} aria-label={`노트 ${title}`}>
      <header className={s.noteHeader}>
        <h2 title={path}>{title}</h2>
        <SaveStatus docKey={key} />
        <InsertSummary onOpen={onOpen} />
        <NoteTaskButton path={path} title={title} selected={() => selected.current?.() ?? ""} />
        <span className={s.spacer} />
        <ViewSwitch mode={mode} off={(view) => whyNotView(path, view, online)} onChoose={choose} />
        <IconButton
          label="넓게 보기"
          pressed={wide}
          icon={<MoveHorizontal size={16} />}
          onClick={() => useNoteViews.getState().setWide(!wide)}
        />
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
          pressed={preview && mode !== "read"}
          disabled={mode === "read"}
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
        locked={subPage.locked ?? (body ? undefined : WAIT_FOR_EDITOR)}
        onRelated={related.ask}
        onSubPage={subPage.ask}
      />
      {subPage.banner}
      {subPage.dialog}
      {related.dialog}
      <OpenError docKey={key} onClose={onClose} />
      <ReadOnlyBar docKey={key} />
      <SaveError docKey={key} />
      <CompareView docKey={key} />
      <RecoveryView docKey={key} />
      {failed && <Banner tone="warn">{EDIT_FAILED}</Banner>}
      <NoteBody
        popout={popout}
        selected={selected}
        path={path}
        candidates={candidates}
        mode={mode}
        failed={failed}
        preview={preview}
        ratio={ratio}
        onRatio={setRatio}
        outline={outline}
        backlinks={backlinks}
        onOpen={onOpen}
        onOpenTarget={onOpenTarget}
      />
    </article>
  );
}
