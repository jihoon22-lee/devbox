// The searchable text of a part while its rich content is off screen.
import type { ReactNode } from "react";
import { headingTag } from "./Blocks";
import s from "./Markdown.module.css";
import { preview } from "./plain";
import type { Block } from "./read";

type Enter = (button: HTMLButtonElement, index: number, copy: boolean) => void;
type Chunks = readonly (readonly Block[])[];
type Heading = { tag: ReturnType<typeof headingTag>; index: number; text: string };

interface Words {
  chunks: Chunks;
  start: number;
  starts?: string;
  list: boolean;
  plain: (string | Heading)[];
  compact?: { text: string; starts?: string };
  firstCode?: number;
  lastCode: number;
}

// Only data from this group. A development JSX element would retain its owner's entire render.
const recent = new WeakMap<readonly Block[], Words>();

/** A Tab from either side must land on the same Copy button as in the formatted part. */
function enterCode(first: number, last: number, enter: Enter) {
  return (
    <button
      type="button"
      className={s.enterCode}
      aria-label="복사"
      onFocus={({ currentTarget, relatedTarget }) => {
        const backwards =
          relatedTarget instanceof Node &&
          (currentTarget.compareDocumentPosition(relatedTarget) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
        enter(currentTarget, backwards ? last : first, false);
      }}
      onClick={({ currentTarget }) => enter(currentTarget, first, true)}
    />
  );
}

function PendingText({ words, enter, brief }: { words: Words; enter: Enter; brief: boolean }) {
  const { start, starts, list, plain, firstCode, lastCode } = words;
  const compact = brief ? words.compact : undefined;
  return (
    <div
      data-plain-chunk
      data-compact={compact ? true : undefined}
      aria-busy={compact ? true : undefined}
      data-chunk={start}
      data-chunk-starts={compact?.starts ?? starts}
      className={list ? `${s.text} ${s.listText}` : s.text}
    >
      {compact?.text ??
        plain.map((word) => {
          if (typeof word === "string") return word;
          const Tag = word.tag;
          return <Tag key={word.index}>{word.text}</Tag>;
        })}
      {firstCode !== undefined && enterCode(firstCode, lastCode, enter)}
    </div>
  );
}

/**
 * Combine adjacent text into one node. Keep each chunk's character offset in that node for
 * rowPlace. Links, paths, folded blocks and other controls still need their own drawing.
 */
export function pendingChunks(
  chunks: Chunks,
  from: number,
  draw: (chunk: readonly Block[], index: number) => ReactNode,
  enter: Enter,
  brief = false,
) {
  const key = chunks[0];
  const observed = typeof IntersectionObserver !== "undefined";
  const prior = key && observed && recent.get(key);
  if (
    prior &&
    prior.start === from &&
    prior.chunks.length === chunks.length &&
    chunks.every((chunk, i) => chunk === prior.chunks[i])
  )
    return [<PendingText key={`text.${from}`} words={prior} enter={enter} brief={brief} />];
  if (prior) recent.delete(key);
  const out: ReactNode[] = [];
  let start = from;
  let plain: Words["plain"] = [];
  let lines: string[] = [];
  let starts: number[] = [];
  let compactStarts: number[] = [];
  let chars = 0;
  let list = false;
  let firstCode: number | undefined;
  let lastCode = 0;
  const words = () => {
    if (lines.length) plain.push(lines.join("\n"));
    lines = [];
  };
  const flush = () => {
    if (!starts.length) return;
    words();
    const group = {
      chunks,
      start,
      starts: starts.length > 1 ? starts.join(",") : undefined,
      list,
      plain,
      compact:
        plain.length > 1
          ? {
              text: plain.map((word) => (typeof word === "string" ? word : word.text)).join("\n"),
              starts: starts.length > 1 ? compactStarts.join(",") : undefined,
            }
          : undefined,
      firstCode,
      lastCode,
    };
    // Only an entirely plain part can be reused. Links and controls always belong to this view.
    if (key && starts.length > 1 && starts.length === chunks.length) recent.set(key, group);
    out.push(<PendingText key={`text.${start}`} words={group} enter={enter} brief={brief} />);
    plain = [];
    starts = [];
    compactStarts = [];
    chars = 0;
    firstCode = undefined;
  };
  chunks.forEach((chunk, at) => {
    const index = from + at;
    const simple = preview(chunk);
    if (!simple) {
      flush();
      out.push(draw(chunk, at));
      return;
    }
    const first = chunk[0];
    const next = chunks[at + 1]?.[0];
    const continuing = first?.kind === "items" && (!first.first || (next?.kind === "items" && !next.first));
    if (list !== continuing) flush();
    list = continuing;
    if (!starts.length) start = index;
    if (simple.heading) words();
    if (lines.length && simple.text) chars++; // The newline between two chunks.
    starts.push(chars);
    // In one text node a newline stands for each block boundary around a heading.
    compactStarts.push(chars + plain.length);
    if (simple.heading) {
      plain.push({ tag: headingTag(simple.heading.name), index, text: simple.heading.text });
      chars += simple.heading.text.length;
    }
    if (simple.text) {
      lines.push(simple.text);
      chars += simple.text.length;
    }
    if (chunk[0]?.kind === "code") {
      firstCode ??= index;
      lastCode = index;
    }
    // With no viewport observations each chunk will be filled in on a later frame.
    if (!observed) flush();
  });
  flush();
  return out;
}
