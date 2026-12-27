// The searchable text of a part while its rich content is off screen.
import type { ReactNode } from "react";
import { headingTag } from "./Blocks";
import s from "./Markdown.module.css";
import { preview } from "./plain";
import type { Block } from "./read";

type Enter = (button: HTMLButtonElement, index: number, copy: boolean) => void;
type Chunks = readonly (readonly Block[])[];

interface Words {
  chunks: Chunks;
  start: number;
  starts?: string;
  list: boolean;
  plain: ReactNode[];
  firstCode?: number;
  lastCode: number;
}

// A development JSX element can retain its owner's entire render. Let the mounted preview
// own these words, never a chunk or the reading cache. A miss just rebuilds this small group.
const recent = new WeakMap<readonly Block[], WeakRef<Words>>();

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

function PendingText({ words, enter }: { words: Words; enter: Enter }) {
  const { start, starts, list, plain, firstCode, lastCode } = words;
  return (
    <div
      data-plain-chunk
      data-chunk={start}
      data-chunk-starts={starts}
      className={list ? `${s.text} ${s.listText}` : s.text}
    >
      {plain}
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
) {
  const key = chunks[0];
  const observed = typeof IntersectionObserver !== "undefined";
  const prior = key && observed && recent.get(key)?.deref();
  if (
    prior &&
    prior.start === from &&
    prior.chunks.length === chunks.length &&
    chunks.every((chunk, i) => chunk === prior.chunks[i])
  )
    return [<PendingText key={`text.${from}`} words={prior} enter={enter} />];
  const out: ReactNode[] = [];
  let start = from;
  let plain: ReactNode[] = [];
  let lines: string[] = [];
  let starts: number[] = [];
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
      firstCode,
      lastCode,
    };
    // Only an entirely plain part can be reused. Links and controls always belong to this view.
    if (key && starts.length > 1 && starts.length === chunks.length) recent.set(key, new WeakRef(group));
    out.push(<PendingText key={`text.${start}`} words={group} enter={enter} />);
    plain = [];
    starts = [];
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
    if (simple.heading) {
      const Heading = headingTag(simple.heading.name);
      plain.push(<Heading key={index}>{simple.heading.text}</Heading>);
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
