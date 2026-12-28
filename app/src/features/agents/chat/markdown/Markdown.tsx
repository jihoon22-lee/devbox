import { memo, type ReactNode, useCallback, useContext, useLayoutEffect, useMemo, useRef, useState } from "react";
import { beforePreviewChange } from "../rowPlace";
import { bindReading, sourceChunk } from "../sourcePlace";
import { type ChunkContext, drawChunk, GrowingContext, guessedHeight } from "./Blocks";
import { deferredParts, ReadingPlace } from "./deferredParts";
import s from "./Markdown.module.css";
import { pendingChunks } from "./pendingChunks";
import type { Block } from "./read";
import { useReadingSource } from "./readingSource";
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

/** A chunk of a long list can contain 40 paragraphs, a chunk of code only one line. */
const TOGETHER = 50;
const ITEMS = 120;
// Several hundred distant headings can produce thousands of DOM nodes before the first paint.
const MANY_CHUNKS = 1024;
// A warm megabyte answer can otherwise create hundreds of observers' targets
// before the first new line is shown. Split into normal parts on approach.
const PREVIEW_GROUP = 6;
// Only the tail of a restored answer is formatted before observation.
const RETURN_CHUNKS = 12;

type ChunksOfText = readonly (readonly Block[])[];

/** A short tail can start halfway down the last screen. The saved line can also be at a part's end. */
function fitsScreen(chunks: ChunksOfText, from: number, end: number) {
  if (end - from > TOGETHER) return false;
  let room = window.innerHeight;
  for (let at = from; at < end; at++) {
    room -= guessedHeight(chunks[at]!);
    if (room < 0) return false;
  }
  return true;
}

function endOf(chunks: ChunksOfText, from: number, limit = TOGETHER) {
  let count = 0;
  let end = from;
  while (end < chunks.length && end < from + limit && count < ITEMS) {
    const chunk = chunks[end++]!;
    const first = chunk[0];
    count += first?.kind === "items" ? first.items.length : chunk.length;
  }
  return end;
}

interface Part extends ChunkContext {
  grouped?: boolean;
  defer?: ReturnType<typeof deferredParts>;
  /** Only a new mount can start in this mode. Growing past the threshold leaves existing text alone. */
  initial?: "rich" | "brief";
  /** Only the chunks in this part. A memoized part must not hold the rest of an old answer. */
  chunks: ChunksOfText;
  from: number;
  growing?: number;
  open: boolean;
  full: boolean;
  goesOn: boolean;
}

const samePart = (before: Part, after: Part) => {
  if (before.chunks.length !== after.chunks.length || before.chunks.some((chunk, i) => chunk !== after.chunks[i]))
    return false;
  if (before.open !== after.open && after.chunks.some(leavesOut)) return false;
  return (
    before.grouped === after.grouped &&
    before.defer === after.defer &&
    before.growing === after.growing &&
    before.full === after.full &&
    before.goesOn === after.goesOn &&
    before.keep === after.keep &&
    before.onPath === after.onPath
  );
};

const Chunks = memo(function ChunksOfPart(part: Part): ReactNode {
  const { chunks, full, defer, from, growing, open, keep, onPath, goesOn, grouped } = part;
  const [shown, setShown] = useState<{ active: boolean; height?: number; brief?: boolean }>(() => ({
    active: !defer || part.initial === "rich",
    brief:
      part.initial === "brief" &&
      chunks.some(([first]) => first?.kind === "node" && first.node.name.includes("Heading")),
  }));
  const restore = useRef<ReturnType<typeof beforePreviewChange>>(undefined);
  const queue = useCallback(
    (el: HTMLDivElement | null) => {
      if (!el || !defer) return;
      return defer(el, (active, height) => {
        restore.current = active && el.hasAttribute("data-pending-part") ? beforePreviewChange(el) : undefined;
        setShown((before) => (active === before.active && !before.brief ? before : { active, height }));
      });
    },
    [defer],
  );
  const height = full ? chunks.reduce((sum, chunk) => sum + guessedHeight(chunk), 0) : 0;
  const pending = !shown.active && !!defer;
  const entering = useRef<{ part: Element; index: number; copy: boolean }>(undefined);
  const enter = (button: HTMLButtonElement, index: number, copy: boolean) => {
    const box = button.closest("[data-part]");
    const part = grouped ? box?.parentElement : box;
    if (!part) return;
    entering.current = { part, index, copy };
    setShown({ active: true });
  };
  useLayoutEffect(() => {
    const asked = entering.current;
    if (!asked && !pending) restore.current?.();
    restore.current = undefined;
    if (pending || !asked) return;
    entering.current = undefined;
    const button = asked.part.querySelector<HTMLButtonElement>(`[data-chunk="${asked.index}"] button`);
    button?.focus();
    if (asked.copy) button?.click();
  }, [pending]);
  if (grouped && shown.active) {
    // The placeholders and their replacements must be siblings: position
    // lookup does a binary search over the direct children of the row.
    const pieces: ReactNode[] = [];
    const focus = entering.current?.index;
    for (let start = 0; start < chunks.length; ) {
      const end = endOf(chunks, start);
      const focusHere = focus !== undefined && focus >= from + start && focus < from + end;
      pieces.push(
        <Chunks
          {...part}
          key={from + start}
          grouped={false}
          from={from + start}
          chunks={chunks.slice(start, end)}
          initial={focusHere ? "rich" : "brief"}
          goesOn={end === chunks.length ? goesOn : continues(chunks[end])}
        />,
      );
      start = end;
    }
    return pieces;
  }
  const draw = (chunk: readonly Block[], at: number) => {
    const index = from + at;
    return (
      <GrowingContext.Provider key={index} value={open && (index === growing || leavesOut(chunk))}>
        <Chunk
          chunk={chunk}
          index={index}
          goesOn={at === chunks.length - 1 ? goesOn : continues(chunks[at + 1])}
          keep={keep}
          onPath={onPath}
        />
      </GrowingContext.Provider>
    );
  };
  return (
    <div
      className={s.part}
      data-part
      data-full={full || undefined}
      ref={defer ? queue : undefined}
      data-pending-part={pending || undefined}
      data-preview-group={grouped || undefined}
      data-restoring-headings={(pending && shown.brief) || undefined}
      style={
        full
          ? { containIntrinsicSize: `auto ${height}px`, height: pending ? shown.height || height : undefined }
          : undefined
      }
    >
      {pending ? pendingChunks(chunks, from, draw, enter, shown.brief) : chunks.map(draw)}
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
  const [savedPlace] = useState(() => (place && keep.startsWith(`${place.position}:`) ? place : undefined));
  const anchor =
    savedPlace &&
    (reading && savedPlace.source !== undefined ? sourceChunk(reading, savedPlace.source) : (savedPlace.chunk ?? 0));
  const bind = useCallback(
    (node: HTMLDivElement | null) => {
      if (node && reading) return bindReading(node, reading);
    },
    [reading],
  );
  // A list of very short items may have thousands of rows in only a few kilobytes.
  const long = text.length >= 64 * 1024;
  const windowed =
    typeof IntersectionObserver === "undefined" ? long && open : long || (reading?.chunks.length ?? 0) >= TOGETHER;
  const queue = useMemo(() => (windowed ? deferredParts() : undefined), [windowed]);
  // The first parse may take several turns. A shorter replacement can shrink
  // the grouped prefix, but an append cannot absorb selected or focused text.
  const boundary = useRef<number>(undefined);
  const count = reading?.chunks.length ?? 0;
  // At the end, a mixed answer can fill many screens before it reaches
  // 4,096 chunks. A saved line still needs nearby parts at their usual size.
  const threshold = anchor === undefined ? MANY_CHUNKS : 4096;
  const initial = count >= threshold && typeof IntersectionObserver !== "undefined" ? count : 0;
  const groupUntil = Math.min(boundary.current ?? initial, Math.max(0, count - 2 * TOGETHER));
  useLayoutEffect(() => {
    if (count) boundary.current = groupUntil;
  }, [count, groupUntil]);
  const latest = useRef(onPath);
  latest.current = onPath;
  const press = useCallback((path: string, line?: number) => latest.current?.(path, line), []);
  const source = useReadingSource(text, !reading && anchor === undefined, height);
  if (source) return source;
  if (!reading)
    return (
      <div data-reading aria-busy="true" className={s.waiting} style={{ minHeight: height }}>
        긴 답변을 그리는 중…
      </div>
    );
  const catchingUp = reading.text !== text;
  const { chunks } = reading;
  const many = chunks.length >= MANY_CHUNKS && typeof IntersectionObserver !== "undefined";
  const parts: ReactNode[] = [];
  for (let from = 0; from < chunks.length; ) {
    // The mount-time boundary stays fixed while an answer grows. A long
    // subsequent stream can go back to normal groups without changing an
    // earlier chunk's parent or breaking a selection.
    const tail = groupUntil > 0 && from + TOGETHER >= groupUntil && from < groupUntil + 2 * TOGETHER;
    const next = endOf(chunks, from, tail ? RETURN_CHUNKS : TOGETHER);
    let end = next;
    if (from < groupUntil && (anchor === undefined || from > anchor + TOGETHER || next <= anchor)) {
      const limit = anchor !== undefined && from <= anchor ? Math.min(groupUntil, anchor) : groupUntil;
      for (let n = 1; n < PREVIEW_GROUP && end < limit; n++) {
        const to = endOf(chunks, end);
        if (to > limit) break;
        end = to;
      }
    }
    const full = end < chunks.length;
    const saved = anchor !== undefined && anchor >= from && anchor < end;
    const adjacent =
      many &&
      full &&
      !saved &&
      (fitsScreen(chunks, end, chunks.length) ||
        (anchor !== undefined && anchor < from && fitsScreen(chunks, anchor + 1, from)));
    parts.push(
      <Chunks
        key={from}
        grouped={end !== next}
        defer={full && !saved ? queue : undefined}
        initial={adjacent ? "rich" : many && full && !saved ? "brief" : undefined}
        chunks={chunks.slice(from, end)}
        full={full}
        goesOn={continues(chunks[end])}
        from={from}
        growing={open && !full ? end - 1 : undefined}
        open={open}
        keep={keep}
        onPath={onPath && press}
      />,
    );
    from = end;
  }
  return (
    <div
      data-markdown
      ref={bind}
      data-reading={catchingUp || undefined}
      aria-busy={catchingUp || undefined}
      className={softBreaks ? `${s.markdown} ${s.soft}` : s.markdown}
    >
      {parts}
    </div>
  );
}
