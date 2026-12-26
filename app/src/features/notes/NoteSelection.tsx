import { EditorView } from "@codemirror/view";
import { type ReactNode, useRef, useState } from "react";
import { QuoteDialog } from "../agents/quotes/QuoteDialog";
import type { QuoteSource } from "../agents/quotes/quote";
import { sendToTransforms } from "../tools/transforms/handoff";
import { SelectionMenu } from "../tools/transforms/SelectionMenu";
import { clippedSelection } from "./editor/closed";
import { noteKey } from "./notePaths";
import s from "./notes.module.css";

export function NoteSelection({
  children,
  path,
  popout,
  edit,
}: {
  children: ReactNode;
  path: string;
  popout: boolean;
  edit: boolean;
}) {
  const selected = useRef<QuoteSource>(undefined);
  const [quote, pick] = useState<{ source: QuoteSource; raw: string }>();
  return (
    <>
      <SelectionMenu
        label="노트 선택 작업"
        className={s.views}
        tabIndex={-1}
        menuKey={!edit}
        getSelection={(host) => {
          const editor = host.querySelector<HTMLElement>(".cm-editor");
          const view = editor && EditorView.findFromDOM(editor);
          if (!view || view.composing) return "";
          const { doc } = view.state;
          const selection = (edit ? clippedSelection(view.state) : undefined) ?? view.state.selection;
          const { from, to, empty } = selection.main;
          if (empty || selection.ranges.length !== 1) return "";
          const first = doc.lineAt(from),
            last = doc.lineAt(to - 1);
          selected.current = {
            kind: "note",
            ...noteKey(path),
            from: first.number,
            to: last.number,
            startColumn: from - first.from,
            endColumn: to - last.from,
          };
          return doc.sliceString(from, to);
        }}
        items={[
          { label: "변환 도구로 보내기", onSelect: (text) => void sendToTransforms(text, "editor") },
          ...(popout
            ? []
            : [
                {
                  label: "대화에 인용",
                  onSelect: (raw: string) => {
                    if (selected.current) pick({ raw, source: selected.current });
                  },
                },
              ]),
        ]}
      >
        {children}
      </SelectionMenu>
      {quote && <QuoteDialog {...quote} onClose={() => pick(undefined)} />}
    </>
  );
}
