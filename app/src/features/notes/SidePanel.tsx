import { EditorView } from "@codemirror/view";
import { useState } from "react";
import { VirtualList } from "../../ui/VirtualList";
import { activeEditors } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import { Backlinks } from "./Backlinks";
import { noteKey } from "./notePaths";
import s from "./notes.module.css";
import type { Heading } from "./outline";
import { PanelSection, type SectionFold } from "./PanelSection";
import { headingNow, useOutline } from "./useOutline";

const ROW = 28;

/** The cursor at the first letter of the heading, and the heading at the top of the editor. In what is read there is no cursor. */
function goTo(path: string, list: Heading[], index: number, onGo?: (at: number) => void) {
  const id = useDocuments.getState().find(noteKey(path))?.id;
  const view = id ? activeEditors.get(id) : undefined;
  if (!view) return;
  const heading = headingNow(view.state, list, index);
  if (!heading) return;
  if (onGo) return onGo(heading.at);
  const marks = /^ {0,3}#{1,6}[ \t]*/.exec(view.state.sliceDoc(heading.at, view.state.doc.lineAt(heading.at).to));
  view.dispatch({
    userEvent: "select.place",
    selection: { anchor: heading.at + (marks?.[0].length ?? 0) },
    effects: EditorView.scrollIntoView(heading.at, { y: "start", yMargin: 8 }),
  });
  view.focus();
}

function Outline({ path, onGo, ...fold }: SectionFold & { path: string; onGo?(at: number): void }) {
  const list = useOutline(path, true);
  return (
    <PanelSection as="nav" name="목차" count={list?.length} {...fold}>
      {list && !list.length && <p className={s.notice}>제목이 없습니다.</p>}
      {!!list?.length && (
        <div className={s.outline} style={{ "--rows": `${list.length * ROW}px` } as React.CSSProperties}>
          <VirtualList
            items={list}
            label="제목 목록"
            rowHeight={ROW}
            renderItem={(heading, index) => (
              <div
                className={s.treeRow}
                style={{ paddingLeft: `calc(var(--space-3) + ${(heading.level - 1) * 12}px)` }}
              >
                <button
                  type="button"
                  className={s.treeButton}
                  title={heading.text}
                  onClick={() => goTo(path, list, index, onGo)}
                >
                  <span className={s.treeLabel}>{heading.text}</span>
                </button>
              </div>
            )}
          />
        </div>
      )}
    </PanelSection>
  );
}

/**
 * The outline and the backlinks beside the editor, or under it in a narrow pane. There they are head
 * lines, and one at a time opens; what is on in a wide pane stays as it was.
 */
export function SidePanel({
  path,
  outline,
  backlinks,
  narrow,
  onOpen,
  onGo,
}: {
  path: string;
  outline: boolean;
  backlinks: boolean;
  narrow: boolean;
  onOpen(path: string): void;
  /** Takes the place of a heading instead of the editor. */
  onGo?(at: number): void;
}) {
  const [opened, setOpened] = useState<"outline" | "backlinks">();
  const fold = (name: "outline" | "backlinks"): SectionFold => ({
    narrow,
    open: opened === name,
    onToggle: () => setOpened((now) => (now === name ? undefined : name)),
  });
  return (
    <div className={s.side}>
      {outline && <Outline path={path} onGo={onGo} {...fold("outline")} />}
      {backlinks && <Backlinks path={path} onOpen={onOpen} {...fold("backlinks")} />}
    </div>
  );
}
