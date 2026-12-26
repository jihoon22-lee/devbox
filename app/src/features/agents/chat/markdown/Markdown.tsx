import { memo, type ReactNode, useCallback, useContext, useRef, useState } from "react";
import { type ChunkContext, drawChunk, GrowingContext, guessedHeight } from "./Blocks";
import { deferredParts, ReadingPlace } from "./deferredParts";
import s from "./Markdown.module.css";
import type { Block } from "./read";
import { useReading } from "./useReading";

/** It goes on with the list of the chunk before it. */
const continues = (chunk: readonly Block[] | undefined) => {
  const first = chunk?.[0];
  return first?.kind === "items" && !first.first;
};

/** A table that draws only its first rows. How to see the others is said in another way once the answer has ended. */
const leavesOut = ([first]: readonly Block[]) => first?.kind === "table" && !!first.rest;

/** Drawn again only when its blocks changed: a chunk whose blocks stayed is the same array. */
const Chunk = memo(function Chunk({
  chunk,
  index,
  goesOn,
  keep,
  onPath,
}: ChunkContext & { chunk: readonly Block[]; index: number; goesOn: boolean }) {
  return (
    <div
      className={s.chunk}
      data-chunk={index}
      data-continued={continues(chunk) || undefined}
      data-goes-on={goesOn || undefined}
      style={{ containIntrinsicSize: `auto ${guessedHeight(chunk)}px` }}
    >
      {drawChunk(chunk, index, { keep, onPath })}
    </div>
  );
});

/** So many chunks are gone through together, by React and by the browser. */
const TOGETHER = 50;

interface Part {
  defer?: ReturnType<typeof deferredParts>;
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
  const end = after.from + TOGETHER;
  for (let index = after.from; index < end; index++) if (before.chunks[index] !== after.chunks[index]) return false;
  const [was, next] = [before.chunks[end], after.chunks[end]];
  if (!was !== !next || continues(was) !== continues(next)) return false;
  if (before.open !== after.open && after.chunks.slice(after.from, end).some(leavesOut)) return false;
  return (
    before.defer === after.defer &&
    before.growing === after.growing &&
    before.keep === after.keep &&
    before.onPath === after.onPath
  );
};

/** The plain form is searchable. Keep the usual nodes for headings, links, paths and expandable rows. */
function plain([block]: readonly Block[]): string | undefined {
  if (block?.kind === "code") return block.code;
  if (block?.kind !== "table" || block.rest) return;
  const text = block.text.slice(block.node.from, block.node.to);
  if (!/[\[<.:@&\\]/.test(text)) return text;
}

/**
 * A long answer has thousands of chunks: each piece of its text would have React and the browser go through all of
 * them. A part that takes no more chunks is one box that the browser leaves out as a whole while it is not on screen.
 */
const Chunks = memo(({ chunks, from, growing, open, keep, onPath, defer }: Part) => {
  const own = chunks.slice(from, from + TOGETHER);
  const full = chunks.length > from + TOGETHER;
  const [ready, setReady] = useState(!defer);
  const queue = useCallback(
    (part: HTMLDivElement | null) => {
      if (part) return defer?.(part, () => setReady(true));
    },
    [defer],
  );
  const height = full ? own.reduce((sum, chunk) => sum + guessedHeight(chunk), 0) : 0;
  const pending = full && !ready && !!defer;
  return (
    <div
      className={s.part}
      data-part
      data-full={full || undefined}
      ref={pending ? queue : undefined}
      data-pending-part={pending || undefined}
      style={full ? { containIntrinsicSize: `auto ${height}px` } : undefined}
    >
      {own.map((chunk, at) => {
        const text = pending ? plain(chunk) : undefined;
        if (text !== undefined)
          return (
            <div key={from + at} data-chunk={from + at} className={s.text}>
              {text}
            </div>
          );
        return (
          <GrowingContext.Provider key={from + at} value={open && (from + at === growing || leavesOut(chunk))}>
            <Chunk
              chunk={chunk}
              index={from + at}
              goesOn={continues(chunks[from + at + 1])}
              keep={keep}
              onPath={onPath}
            />
          </GrowingContext.Provider>
        );
      })}
    </div>
  );
}, samePart);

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
  const reading = useReading(text, open, keep);
  const place = useContext(ReadingPlace);
  const [initial] = useState(() => {
    if (!open) return;
    const anchor =
      place && keep.startsWith(`${place.position}:`) ? Math.floor((place.chunk ?? 0) / TOGETHER) : undefined;
    return { anchor, queue: deferredParts() };
  });
  const latest = useRef(onPath);
  latest.current = onPath;
  const press = useCallback((path: string, line?: number) => latest.current?.(path, line), []);
  if (!reading)
    return (
      <div data-reading aria-busy="true" className={s.waiting} style={{ minHeight: height }}>
        긴 답변을 그리는 중…
      </div>
    );
  const catchingUp = reading.text !== text;
  const { chunks } = reading;
  const last = chunks.length - 1;
  return (
    <div
      data-reading={catchingUp || undefined}
      aria-busy={catchingUp || undefined}
      className={softBreaks ? `${s.markdown} ${s.soft}` : s.markdown}
    >
      {Array.from({ length: Math.ceil(chunks.length / TOGETHER) }, (_, part) => {
        const from = part * TOGETHER;
        const growing = open && last < from + TOGETHER ? last : undefined;
        return (
          <Chunks
            key={from}
            defer={
              initial &&
              text.length >= 64 * 1024 &&
              from + 2 * TOGETHER <= chunks.length &&
              (initial.anchor === undefined || Math.abs(initial.anchor - part) > 1)
                ? initial.queue
                : undefined
            }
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
