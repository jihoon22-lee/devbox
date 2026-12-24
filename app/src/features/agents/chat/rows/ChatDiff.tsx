import { type CSSProperties, type ReactNode, useMemo } from "react";
import type { ChatFile } from "../../../../rpc/gen/rpc";
import { DiffView } from "../../../../ui";
import { type DiffFile, groupsOf, parseUnifiedDiff } from "../../../../ui/diff";
import s from "../Chat.module.css";
import { cutText } from "../chatText";
import { useOpened } from "../opened";
import { LeftOut, More } from "./Output";

const SHOWN = 40;

const linesOf = (diff: string) => (diff ? diff.replace(/\n$/, "").split("\n") : []);
/** A line of the change itself: not where it stands, and not a word of Git's about it. */
const isContent = (line: string) => !line.startsWith("@@") && !line.startsWith("\\");
const count = (file: DiffFile) => file.hunks.reduce((sum, { lines }) => sum + lines.length, 0);

/**
 * The parsed change. `undefined` when there is no line in it, or when the parser lost one: without a word, so
 * they are counted.
 */
function parsed({ diff, leftOut }: ChatFile): DiffFile | undefined {
  // Behind a cut the numbers are wrong.
  if (leftOut > 0) return undefined;
  const [file] = parseUnifiedDiff(`diff --git a/x b/x\n${diff}`);
  if (!file || file.binary) return undefined;
  const lines = file.hunks.flatMap((hunk) => hunk.lines).filter((line) => line.kind !== "meta");
  return lines.length > 0 && lines.length === linesOf(diff).filter(isContent).length ? file : undefined;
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

/** The change as characters, with the colours of its lines. */
function Raw({ lines }: { lines: string[] }) {
  return (
    <div className={s.raw} aria-label="파일 변경 내용">
      {groupsOf(lines).map((group, at) => (
        <div key={at} data-group style={{ "--lines": group.length } as CSSProperties}>
          {group.map((line, index) => (
            <div key={index} data-kind={KIND[line.charAt(0)] ?? "ctx"}>
              {line || " "}
            </div>
          ))}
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
}: {
  file: ChatFile;
  keep: string;
  /** How many lines are drawn. Without it: 40, and [모두 보기]. */
  lines?: number;
  wrap?: boolean;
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
      <LeftOut bytes={leftOut} />
      {!diff && !leftOut && <Empty {...file} />}
      {total > 0 && (
        <div className={s.diff} data-long={limit > SHOWN || undefined} data-wrap={wrap || undefined}>
          {view ? (
            <DiffView file={cut(view, limit)} maxLines={limit} wrap={wrap} />
          ) : (
            <Raw lines={raw.slice(0, limit)} />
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
