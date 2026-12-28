import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import s from "./Markdown.module.css";
import { hasPrefix } from "./own";

// Let the browser skip layout of distant source text while the Markdown parser
// catches up. Slices are plain text, including any link or raw HTML syntax.
const SIZE = 16 * 1024;

function source(text: string, ends: readonly number[] = []) {
  const pieces: ReactNode[] = [];
  let from = 0;
  let words: string[] = [];
  const flush = (end: number) => {
    pieces.push(
      <span key={from} data-source-start={from} data-source-end={end} className={s.sourcePart}>
        {words}
      </span>,
    );
    words = [];
    from = end;
  };
  // Keep one Text node per selected extension, without creating extra layout
  // boxes. Reuse exactly the same boundaries as before selection started.
  let at = 0;
  for (const to of [...ends, text.length]) {
    while (at < to) {
      let end = Math.min(from + SIZE, to);
      if (end < to) {
        const edge = Math.max(at, end - SIZE / 4);
        const tail = text.slice(edge, end);
        const line = Math.max(tail.lastIndexOf("\n"), tail.lastIndexOf(" "));
        if (line >= 0) end = edge + line + 1;
        else if (text.charCodeAt(end - 1) === 13 || text.codePointAt(end - 1)! > 0xffff) end--;
      }
      if (at < end) words.push(text.slice(at, end));
      if (end < to || end === from + SIZE) flush(end);
      at = end;
    }
  }
  if (words.length) flush(text.length);
  return pieces;
}

type Held = { text: string; ends: number[] };

/** A selection in the source has no reliable coordinates in rendered Markdown.
 * Finish parsing, but wait until it leaves to exchange the source for rich text. */
export function useReadingSource(text: string, waiting: boolean, height?: number) {
  const box = useRef<HTMLDivElement>(null);
  const pressed = useRef(false);
  const [saved, save] = useState<Held>();
  const keep = saved && hasPrefix(text, saved.text) ? saved : undefined;
  const showing = waiting || !!keep;
  useLayoutEffect(() => {
    if (saved && !keep) {
      pressed.current = false;
      save(undefined);
    }
    const node = box.current;
    if (!node || !showing) return;
    const doc = node.ownerDocument;
    const check = () => {
      const selection = doc.getSelection();
      const selected = selection?.rangeCount && !selection.isCollapsed && selection.getRangeAt(0).intersectsNode(node);
      if (!selected && !pressed.current) save(undefined);
      else if (keep?.text !== text) save({ text, ends: [...(keep?.ends ?? []), text.length] });
    };
    const start = () => {
      pressed.current = true;
      check();
    };
    const stop = () => {
      pressed.current = false;
      check();
    };
    const find = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.altKey || event.isComposing) return;
      const control = event.ctrlKey || event.metaKey;
      if ((!control && event.key === "F3") || (control && !event.shiftKey && event.key.toLowerCase() === "f"))
        node.dataset.finding = "";
    };
    node.addEventListener("pointerdown", start, true);
    doc.addEventListener("pointerup", stop, true);
    doc.addEventListener("pointercancel", stop, true);
    doc.defaultView?.addEventListener("keydown", find);
    doc.defaultView?.addEventListener("blur", stop);
    doc.addEventListener("selectionchange", check);
    return () => {
      node.removeEventListener("pointerdown", start, true);
      doc.removeEventListener("pointerup", stop, true);
      doc.removeEventListener("pointercancel", stop, true);
      doc.defaultView?.removeEventListener("keydown", find);
      doc.defaultView?.removeEventListener("blur", stop);
      doc.removeEventListener("selectionchange", check);
    };
  }, [showing, saved, keep, text]);
  if (!showing) return;
  return (
    <div
      key="source"
      ref={box}
      data-reading
      data-source
      role="group"
      aria-label="원문"
      aria-busy={waiting || undefined}
      className={s.source}
      style={{ minHeight: height }}
    >
      {source(text, keep?.ends)}
    </div>
  );
}
