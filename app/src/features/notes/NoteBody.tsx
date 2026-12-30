import {
  type CSSProperties,
  type Ref,
  useCallback,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { SplitPane, useToasts } from "../../ui";
import { deferredScreen } from "../../ui/deferredScreen";
import { useNarrow } from "../../ui/useNarrow";
import type { Target } from "../../workbench/target";
import { documentText } from "../documents/documentText";
import { activeEditors } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import { visibleTrustText as visible } from "../projects/visibleTrustText";
import { BlockMenu, type BlockMenuRef } from "./BlockMenu";
import type { Spot } from "./blocks/insert";
import { CreateDatabase } from "./database/CreateDatabase";
import { RowPanel } from "./database/RowPanel";
import rowStyles from "./database/rowPanel.module.css";
import { useDatabaseSlot } from "./database/slot";
import { noteFront, useRow } from "./database/useRow";
import { editLayer } from "./editor";
import { clippedSelection } from "./editor/closed";
import { maybeRow } from "./editor/drawn/properties";
import { bodyStart } from "./editor/front";
import { insertDatabase } from "./editor/slash";
import { frontEnd } from "./markdown/front";
import { NoteEditor } from "./NoteEditor";
import { NoteSelection } from "./NoteSelection";
import { noteKey, stem } from "./notePaths";
import { requestPlace, useForgetFound, usePlaces } from "./notePlace";
import s from "./notes.module.css";
import { type NoteMode, useNoteViews } from "./noteViews";
import { Preview } from "./Preview";
import { ReadView } from "./ReadView";
import { SidePanel } from "./SidePanel";
import { useNoteLinks } from "./useNoteLinks";
import { useNoteScreen } from "./useNoteScreen";
import type { WikiCandidate } from "./wikiComplete";

const DatabaseBlock = deferredScreen(
  "데이터베이스",
  async () => (await import("./database/DatabaseBlock")).DatabaseBlock,
);

const NO_HEADINGS = "읽기 보기에서는 이 노트의 제목 자리를 알 수 없습니다. 편집이나 원문 보기에서 눌러 주세요.";

/**
 * The note in the chosen view, a preview split beside the editor, and the side panel, which goes under
 * them in a narrow pane. The editor stays mounted in the reading view: it holds the text and its undo.
 */
export function NoteBody({
  popout = false,
  selected,
  path,
  candidates,
  mode: wanted,
  failed,
  preview,
  ratio,
  onRatio,
  outline,
  backlinks,
  onOpen,
  onOpenTarget,
}: {
  /** Reads the source of what is selected in the view on the screen; empty when nothing is. */
  popout?: boolean;
  selected?: Ref<() => string>;
  path: string;
  candidates: WikiCandidate[];
  /** The view that is chosen. It is on the screen once it can be. */
  mode: NoteMode;
  /** The edit view of this note threw. */
  failed: boolean;
  preview: boolean;
  ratio: number;
  onRatio(ratio: number): void;
  outline: boolean;
  backlinks: boolean;
  onOpen(path: string, show?: "behind"): void;
  onOpenTarget?(target: Target, show?: "behind"): void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [placing, place] = useState<{ spot: Spot; id: string }>();
  const narrow = useNarrow(box, 640);
  const wide = useNoteViews((views) => views.wide);
  const docId = useDocuments((docs) => docs.find(noteKey(path))?.id);
  const front = useDocuments((store) => {
    const text = documentText(store.find(noteKey(path)));
    if (text === undefined || typeof text === "string") return noteFront(text ?? "");
    const shown = docId ? activeEditors.get(docId)?.state : undefined;
    const end = shown?.doc === text.doc ? bodyStart(shown) : frontEnd(text.doc);
    return text.doc.sliceString(0, end);
  });
  const candidate = maybeRow(front);
  const { row, error, reload } = useRow(path, candidate);
  const hit = usePlaces((state) => state.places[path]);
  const waitForRow =
    candidate && !row && !error && hit && "found" in hit && hit.found.atUtf16 < front.replaceAll("\r\n", "\n").length;
  const screen = useNoteScreen(path, docId, wanted, failed);
  const { reading, rendering, reader } = screen;
  useForgetFound(path, reading && rendering.error !== undefined);
  const drawn = useDocuments(
    (docs) => !!rendering.drawing && rendering.drawing.text === docs.find(noteKey(path))?.text,
  );
  if (placing && (placing.id !== docId || screen.mode !== "edit")) place(undefined);
  const { slot, show, editor } = useDatabaseSlot(path, screen.docId);
  const text = () => useDocuments.getState().find(noteKey(path))?.text ?? "";
  // While the reader is still on screen it would consume the editor's request.
  const pendingSource = useRef<{ path: string; at: number; focus?: boolean }>(undefined);
  useLayoutEffect(() => {
    const pending = pendingSource.current;
    if (!pending) return;
    if (pending.path === path && screen.mode === "source") {
      const view = docId && activeEditors.get(docId);
      if (pending.focus && view) {
        view.focus();
        view.dispatch({
          selection: { anchor: Math.min(pending.at, view.state.doc.length) },
          userEvent: "select.place",
        });
      }
      requestPlace(path, { at: pending.at });
    }
    if (pending.path !== path || screen.mode === "source") pendingSource.current = undefined;
  }, [path, screen.mode, docId]);
  const source = (line: number, focus = false) => {
    const doc = docId ? activeEditors.get(docId)?.state.doc : undefined;
    const at = doc?.line(Math.min(doc.lines, Math.max(1, line))).from ?? 0;
    sourceAt(at, focus);
  };
  const sourceAt = (at: number, focus = false) => {
    if (screen.mode === "source") requestPlace(path, { at });
    else {
      pendingSource.current = { path, at, focus };
      useNoteViews.getState().choose(path, "source");
    }
  };
  const split = preview && !reading;
  useImperativeHandle(selected, () => () => {
    if (reading) return reader.current?.picked() ?? "";
    const state = screen.docId ? activeEditors.get(screen.docId)?.state : undefined;
    const picked = state && screen.mode === "edit" ? clippedSelection(state) : undefined;
    const ranges = (picked ?? state?.selection)?.ranges.filter((range) => !range.empty) ?? [];
    return ranges.map(({ from, to }) => state?.sliceDoc(from, to)).join("\n");
  });
  const { follow, choice } = useNoteLinks(path, onOpen, onOpenTarget);
  const blockMenu = useRef<BlockMenuRef>(null);
  const onLayerFailed = useCallback(() => {
    if (docId) useNoteViews.getState().fail(docId);
  }, [docId]);
  // The editor sees only its box change, and its text has another width inside it.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `wide` is what changes that width
  useLayoutEffect(() => {
    if (docId) activeEditors.get(docId)?.requestMeasure();
  }, [docId, wide]);
  /** The line at `at` of the text as it is now, in what is read. */
  const goTo = (at: number) => {
    if (!rendering.drawing && rendering.error === undefined) return;
    const text = useDocuments.getState().find(noteKey(path))?.text ?? "";
    if (!reader.current?.show(at, text)) useToasts.getState().push({ tone: "warn", title: NO_HEADINGS });
  };
  return (
    <div
      ref={box}
      className={s.workspace}
      style={wide ? ({ "--note-width": "none" } as CSSProperties) : undefined}
      data-preview={split ? "on" : "off"}
      data-narrow={narrow || undefined}
    >
      <SplitPane dir="row" ratio={split ? ratio : 1} min={split ? 0.15 : 0} onRatio={onRatio} label="미리보기 너비">
        <div ref={screen.area} className={rowStyles.noteColumn}>
          {screen.mode !== "source" && row?.row && (
            <RowPanel
              key={path}
              answer={row}
              front={front}
              reload={reload}
              onOpen={onOpen}
              onSource={(line) => source(line, true)}
            />
          )}
          <div className={rowStyles.bodyArea}>
            <div className={s.views} style={reading ? { display: "none" } : undefined}>
              <NoteSelection path={path} popout={popout} edit={screen.mode === "edit"}>
                <NoteEditor
                  isRow={!!row?.row}
                  database={editor}
                  onSource={sourceAt}
                  onNewDatabase={(spot) => {
                    if (docId) place({ spot, id: docId });
                  }}
                  path={path}
                  candidates={candidates}
                  hidden={reading}
                  waitingForRead={!reading && wanted === "read"}
                  layer={screen.mode === "edit" ? editLayer : undefined}
                  place={screen.place}
                  onLayerFailed={onLayerFailed}
                  onFollow={follow}
                  onMenu={(at, items, label) => blockMenu.current?.open(at, items, label)}
                  goTo={reading ? goTo : undefined}
                  goToFound={reading ? (at) => reader.current?.showFound(at) : undefined}
                  arrived={screen.mode === "edit" ? !waitForRow : !reading || drawn}
                />
              </NoteSelection>
            </div>
            {reading && (
              <ReadView
                key={screen.docId}
                ref={reader}
                database={slot}
                path={path}
                rendering={rendering}
                kept={screen.kept}
                staying={wanted === "read"}
                onOpen={onOpen}
                onOpenTarget={onOpenTarget}
              />
            )}
          </div>
        </div>
        {/* Its own for each note: a popout must not keep showing the former one. */}
        {split ? (
          <Preview
            database={slot}
            besideEditor={screen.mode === "edit"}
            key={path}
            path={path}
            onOpenNote={onOpen}
            onOpenTarget={onOpenTarget}
          />
        ) : null}
      </SplitPane>
      {(outline || backlinks) && (
        <SidePanel
          path={path}
          outline={outline}
          backlinks={backlinks}
          narrow={narrow}
          onOpen={onOpen}
          onGo={
            reading
              ? (at) => {
                  goTo(at);
                  reader.current?.focus();
                }
              : undefined
          }
        />
      )}
      {slot &&
        show &&
        createPortal(<DatabaseBlock path={path} text={text} onOpen={onOpen} onSource={source} />, slot.host)}
      {placing && placing.id === docId && screen.mode === "edit" && (
        <CreateDatabase
          name={visible(candidates.find((item) => item.path === path)?.title.trim() || stem(path))}
          onClose={() => place(undefined)}
          insert={(id) => {
            const view = activeEditors.get(placing.id);
            return !!view && insertDatabase(view, placing.spot, id);
          }}
        />
      )}
      {choice}
      <BlockMenu ref={blockMenu} path={path} view={() => (docId ? activeEditors.get(docId) : undefined)} />
    </div>
  );
}
