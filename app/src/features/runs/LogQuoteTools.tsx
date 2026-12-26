import { useRef, useState } from "react";
import type { LogLine } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { mainWindow } from "../../shell/mainWindow";
import { Button } from "../../ui";
import { sendToNote } from "../notes/sendToNote";
import { sendToTransforms } from "../tools/transforms/handoff";
import { shownText } from "./LogBody";
import { capLines, type PickedLog, useLogSelection } from "./logSelection";
import type { LogRow } from "./logState";
import { pickedLines, pickedLog, sourceNames } from "./noteLog";
import { QuoteDialog } from "./QuoteDialog";

/** What a log list needs to pick lines, send them to the transforms and quote them in a conversation. */
export function useLogQuote(rows: readonly LogRow[], projectId?: string) {
  const { client } = useRpcSession();
  const note = useRef<ReturnType<typeof pickedLog>>(null);
  const selection = useLogSelection(rows);
  const visible = useRef<{ start: number; end: number } | null>(null);
  const [quoting, setQuoting] = useState<PickedLog | null>(null);
  // A popout would write every task's draft from its own old copy.
  const available = mainWindow();
  const menuPick = useRef<PickedLog | null>(null);
  const host = useRef<HTMLDivElement | null>(null);
  const quote = () => {
    const range = visible.current;
    const shown = range ? rows.slice(range.start, range.end + 1) : [];
    const native = host.current ? selection.native(host.current) : [];
    const picked =
      selection.picked() ?? capLines(native.length ? native : shown.filter((row): row is LogLine => !("gap" in row)));
    if (picked.lines.length) setQuoting(picked);
  };
  return {
    selection,
    host,
    visible,
    getSelection: (element: HTMLElement) => {
      const lines = selection.all();
      const native = selection.native(element);
      // Only a browser selection within the same single row can refine a remembered pick.
      const partial = lines.length === 1 && lines[0] === native[0] && native.length === 1;
      const fragment = !lines.length || partial ? pickedLog(element, rows) : null;
      note.current = fragment ?? (lines.length ? pickedLines(lines) : null);
      menuPick.current = lines.length ? capLines(lines) : native.length ? capLines(native) : null;
      // Over several lines a browser selection goes wrong: the virtual list removes rows and reuses them.
      if (native.length && (!lines.length || partial)) {
        const browser = window.getSelection();
        if (browser && element.contains(browser.anchorNode) && element.contains(browser.focusNode)) {
          const text = browser.toString();
          if (text) return text;
        }
      }
      return lines.map(shownText).join("\n") || note.current?.text || "";
    },
    items: [
      { label: "변환 도구로 보내기", onSelect: (text: string) => void sendToTransforms(text, "log") },
      ...(available
        ? [
            {
              label: "대화에 인용",
              onSelect: () => {
                const picked = menuPick.current;
                if (picked?.lines.length) setQuoting(picked);
              },
            },
          ]
        : []),
      {
        label: "노트로 보내기",
        onSelect: () => {
          const picked = note.current;
          if (picked) sendToNote({ text: picked.text, sources: sourceNames(client, picked.sources) });
        },
      },
    ],
    button: available && (
      <Button
        size="sm"
        title="선택한 줄을 인용합니다. 선택하지 않았으면 보이는 줄입니다."
        disabled={!rows.some((row) => !("gap" in row))}
        onClick={quote}
      >
        대화에 인용
      </Button>
    ),
    dialog: quoting && <QuoteDialog picked={quoting} projectId={projectId} onClose={() => setQuoting(null)} />,
  };
}
