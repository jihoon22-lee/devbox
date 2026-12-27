// The searchable text of a part while its rich content is off screen.
import type { ReactNode } from "react";
import { headingTag } from "./Blocks";
import s from "./Markdown.module.css";
import { preview } from "./plain";
import type { Block } from "./read";

type Enter = (button: HTMLButtonElement, index: number, copy: boolean) => void;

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

/**
 * Combine adjacent text into one node. Keep each chunk's character offset in that node for
 * rowPlace. Links, paths, folded blocks and other controls still need their own drawing.
 */
export function pendingChunks(
  chunks: readonly (readonly Block[])[],
  from: number,
  draw: (chunk: readonly Block[], index: number) => ReactNode,
  enter: Enter,
) {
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
    out.push(
      <div
        key={`text.${start}`}
        data-plain-chunk
        data-chunk={start}
        data-chunk-starts={starts.length > 1 ? starts.join(",") : undefined}
        className={list ? `${s.text} ${s.listText}` : s.text}
      >
        {plain}
        {firstCode !== undefined && enterCode(firstCode, lastCode, enter)}
      </div>,
    );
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
    if (typeof IntersectionObserver === "undefined") flush();
  });
  flush();
  return out;
}
