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

/** So many chunks are gone through together. */
const TOGETHER = 50;

interface Part {
  chunks: readonly (readonly Block[])[];
  /** The first of them that belongs to this part. */
  from: number;
  /** The one that still grows, if it is in this part. */
  growing?: number;
  open: boolean;
  keep: string;
  onPath: ChunkContext["onPath"];
}

const samePart = (before: Part, after: Part) => {
  for (let index = after.from; index < after.from + TOGETHER; index++)
    if (before.chunks[index] !== after.chunks[index]) return false;
  const { growing, open, keep, onPath } = after;
  return before.growing === growing && before.open === open && before.keep === keep && before.onPath === onPath;
};

/** A long answer has thousands of chunks: each piece of its text would have React go through all of them. */
const Chunks = memo(
  ({ chunks, from, growing, open, keep, onPath }: Part) =>
    chunks.slice(from, from + TOGETHER).map((chunk, at) => (
      <GrowingContext.Provider key={from + at} value={open && (from + at === growing || chunk[0]?.kind === "table")}>
        <Chunk chunk={chunk} index={from + at} keep={keep} onPath={onPath} />
      </GrowingContext.Provider>
    )),
  samePart,
);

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
  const { chunks } = reading;
  const last = chunks.length - 1;
  return (
    <div className={softBreaks ? `${s.markdown} ${s.soft}` : s.markdown}>
      {Array.from({ length: Math.ceil(chunks.length / TOGETHER) }, (_, part) => {
        const from = part * TOGETHER;
        const growing = open && last < from + TOGETHER ? last : undefined;
        return (
          <Chunks
            key={from}
            chunks={chunks}
            from={from}
            growing={growing}
            open={open}
            keep={keep}
            onPath={onPath && press}
          />
        );
      })}
    </div>
  );
}
