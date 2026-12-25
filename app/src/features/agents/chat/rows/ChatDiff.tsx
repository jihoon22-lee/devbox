import { type CSSProperties, type ReactNode, useMemo, useState } from "react";
import type { ChatFile } from "../../../../rpc/gen/rpc";
import { DiffView } from "../../../../ui";
import { type DiffFile, type DiffRange, groupsOf, parseUnifiedDiff } from "../../../../ui/diff";
import s from "../Chat.module.css";
import { cutText } from "../chatText";
import { useOpened } from "../opened";
import { LeftOut, More } from "./Output";

const SHOWN = 40;

export const linesOf = (diff: string) => (diff ? diff.replace(/\n$/, "").split("\n") : []);
const count = (file: DiffFile) => file.hunks.reduce((sum, { lines }) => sum + lines.length, 0);

/**
 * The parsed change. `undefined` when the view would leave out a line, also one of Git's own (`@@`, `\`): the
 * parser loses it without a word, so they are counted. The lock of an approval relies on it.
 */
function parsed({ diff, leftOut }: ChatFile): DiffFile | undefined {
  // Behind a cut the numbers are wrong.
  if (leftOut > 0) return undefined;
  const [file] = parseUnifiedDiff(`diff --git a/x b/x\n${diff}`);
  if (!file || file.binary) return undefined;
  // A place without lines is not drawn.
  const drawn = file.hunks.reduce((sum, { lines }) => sum + (lines.length && 1 + lines.length), 0);
  return drawn === linesOf(diff).length ? file : undefined;
}

/** The first lines only, so that the view does not speak of the ones that [모두 보기] shows. */
function cut(file: DiffFile, limit: number): DiffFile {
  let left = limit;
  const hunks = file.hunks.map((hunk) => {
    const lines = hunk.lines.slice(0, left);
    left -= lines.length;
    return { ...hunk, lines };
  });
  return { ...file, hunks };
}

const KIND: Record<string, string> = { "+": "add", "-": "del", "@": "meta", "\\": "meta" };

interface Selection {
  onSelectLines?: (range: DiffRange | { text: string }) => void;
  /** Show hidden characters without rewriting the text sent for masking. */
  showText?: (line: string) => string;
}
/** A difference without reliable line numbers. A range must not cross an omission. */
function Raw({ lines, showText, onSelectLines, cut }: { lines: string[]; cut: boolean } & Selection) {
  const [anchor, setAnchor] = useState<number>();
  const select = (at: number, shift: boolean) => {
    const start = shift && !cut && anchor !== undefined ? anchor : at;
    setAnchor(start);
    onSelectLines?.({ text: lines.slice(Math.min(start, at), Math.max(start, at) + 1).join("\n") });
  };
  return (
    <div className={s.raw} aria-label="파일 변경 내용">
      {groupsOf(lines.map((line, index) => ({ line, index }))).map((group, at) => (
        <div key={at} data-group style={{ "--lines": group.length } as CSSProperties}>
          {group.map(({ line, index }) => {
            const text = (showText?.(line) ?? line) || " ";
            const kind = KIND[line.charAt(0)] ?? "ctx";
            return onSelectLines ? (
              <button type="button" key={index} data-kind={kind} onClick={(event) => select(index, event.shiftKey)}>
                {text}
              </button>
            ) : (
              <div key={index} data-kind={kind}>
                {text}
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}

/** What it means that a change has no text. */
function Empty({ change }: ChatFile) {
  if (change.type === "add" || change.type === "write") return <p className={s.note}>빈 파일입니다</p>;
  return change.type === "edit" ? <p className={s.note}>변경 내용을 받지 못했습니다</p> : null;
}

/** The change of one file, every line of it. */
export function ChatDiff({
  file,
  keep,
  lines,
  wrap,
  omission,
  showText,
  onSelectLines,
}: Selection & {
  file: ChatFile;
  keep: string;
  /** How many lines are drawn. Without it: 40, and [모두 보기]. */
  lines?: number;
  wrap?: boolean;
  omission?: ReactNode;
}): ReactNode {
  const [all, setAll] = useOpened(`${keep}:all`, false);
  const { diff, leftOut } = file;
  // biome-ignore lint/correctness/useExhaustiveDependencies: A row that changed elsewhere brings a new file.
  const view = useMemo(() => parsed(file), [diff, leftOut]);
  const raw = useMemo(() => linesOf(diff), [diff]);
  const total = view ? count(view) : raw.length;
  const limit = lines ?? (all ? total : SHOWN);
  return (
    <>
      {omission ?? <LeftOut bytes={leftOut} />}
      {!diff && !leftOut && <Empty {...file} />}
      {total > 0 && (
        <div className={s.diff} data-long={limit > SHOWN || undefined} data-wrap={wrap || undefined}>
          {view ? (
            <DiffView
              showText={showText}
              onSelectLines={onSelectLines}
              file={cut(view, limit)}
              maxLines={limit}
              wrap={wrap}
            />
          ) : (
            <Raw
              key={diff}
              lines={raw.slice(0, limit)}
              cut={leftOut > 0}
              showText={showText}
              onSelectLines={onSelectLines}
            />
          )}
        </div>
      )}
      {total > limit &&
        (lines === undefined ? (
          <More lines={total} cut={cutText("처음", limit, total - limit)} onClick={() => setAll(true)} />
        ) : (
          <p className={s.note}>변경 내용이 길어 {lines.toLocaleString("ko")}줄까지만 표시합니다.</p>
        ))}
    </>
  );
}
