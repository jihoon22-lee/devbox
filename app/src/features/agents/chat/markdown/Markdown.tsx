import { memo, type ReactNode, useCallback, useRef } from "react";
import { type ChunkContext, drawChunk, GrowingContext, guessedHeight } from "./Blocks";
import s from "./Markdown.module.css";
import type { Block } from "./read";
import { useReading } from "./useReading";

/** Drawn again only when its blocks changed: a chunk whose blocks stayed is the same array. */
const Chunk = memo(function Chunk({
  chunk,
  index,
  keep,
  onPath,
}: ChunkContext & { chunk: readonly Block[]; index: number }) {
  const [first] = chunk;
  return (
    <div
      className={s.chunk}
      data-chunk={index}
      // It goes on the list of the chunk before it.
      data-continued={(first?.kind === "items" && !first.first) || undefined}
      style={{ containIntrinsicSize: `auto ${guessedHeight(chunk)}px` }}
    >
      {drawChunk(chunk, index, { keep, onPath })}
    </div>
  );
});

export function Markdown({
  text,
  open,
  keep,
  softBreaks,
  onPath,
  height,
}: {
  text: string;
  /** The text still grows. */
  open: boolean;
  /** What opened code and tables are remembered by: "<position>:<part>". */
  keep: string;
  /** Show the line breaks of the text. */
  softBreaks?: boolean;
  /** A file path in the text was pressed. Without it a path is text. */
  onPath?(path: string, line?: number): void;
  /** The height measured before, held while a long text is read for the first time. */
  height?: number;
}): ReactNode {
  const reading = useReading(text, open);
  const latest = useRef(onPath);
  latest.current = onPath;
  const press = useCallback((path: string, line?: number) => latest.current?.(path, line), []);
  if (!reading)
    return (
      <div className={s.waiting} style={{ minHeight: height }}>
        긴 답변을 그리는 중…
      </div>
    );
  return (
    <div className={softBreaks ? `${s.markdown} ${s.soft}` : s.markdown}>
      {reading.chunks.map((chunk, index) => (
        <GrowingContext.Provider
          key={index}
          value={open && (index === reading.chunks.length - 1 || chunk[0]?.kind === "table")}
        >
          <Chunk chunk={chunk} index={index} keep={keep} onPath={onPath && press} />
        </GrowingContext.Provider>
      ))}
    </div>
  );
}
