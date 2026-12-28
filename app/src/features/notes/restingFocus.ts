import type { ReadBlock } from "./readMarks";
import { visibleText } from "./restingCallouts";
import { restingSpan } from "./restingText";

export interface SectionEntry {
  target: HTMLElement;
  restore?: () => void;
}

/** Task marks and block boundaries can add different numbers of line ends.
 * Require every nonempty line to agree in order, including repeated lines. */
function character(source: string, at: number, visible: string) {
  if (source === visible) return at;
  // An off-screen paragraph trims the block edges. Keep offsets inside the
  // original text (including indentation in code) and skip only its padding.
  const start = visible.indexOf(source);
  if (start >= 0 && !visible.slice(0, start).trim() && !visible.slice(start + source.length).trim()) return start + at;
  const lines = visible.matchAll(/[^\n]+/g);
  let result: number | undefined;
  for (const line of source.matchAll(/[^\n]+/g)) {
    const next = lines.next().value;
    if (!next || line[0] !== next[0]) return;
    const column = at - line.index;
    if (column >= 0 && column < line[0].length) result = next.index + column;
  }
  if (lines.next().done) return result;
}

/** Only focus may replace a selected section. Match each endpoint by source
 * block and exact visible text while the sanitized content is still detached. */
export function mapRestingSelection(mark: ReadBlock, content: DocumentFragment, rows: ReadBlock[]) {
  const box = mark.element;
  const selection = box.ownerDocument.getSelection();
  if (!selection || selection.rangeCount !== 1 || selection.isCollapsed) return;
  const range = selection.getRangeAt(0);
  const point = (node: Node | null, offset: number) => {
    if (!node) return;
    if (!box.contains(node)) return { node, offset };
    if (!(node instanceof Text)) return;
    const span = restingSpan(node, offset, mark);
    if (!span) return;
    const index = rows.findIndex(({ at }) => at === span.at);
    if (index < 0) return;

    // At inline boundaries, start on the right and end on the left. An
    // image label or other synthetic text has no matching native endpoint.
    const end = range.endContainer === node && range.endOffset === offset ? 1 : 0;
    const parts: { node: Text; start: number; length: number }[] = [];
    const text = visibleText(rows, index, (part, start, value) => {
      parts.push({ node: part, start, length: value.length });
    });
    const at = character(node.data.slice(span.start, span.stop), offset - span.start - end, text);
    if (at === undefined) return;
    const part = parts.find(({ start, length }) => at >= start && at < start + length);
    if (part) return { node: part.node, offset: part.node.length - part.length + at - part.start + end };
  };
  const anchor = point(selection.anchorNode, selection.anchorOffset);
  const focus = point(selection.focusNode, selection.focusOffset);
  if (!anchor || !focus) return;

  // Even two real endpoints can span a synthetic image or diagram label.
  // Compare just the selected part of this section before replacing it.
  const original = range.cloneRange();
  const mapped = content.ownerDocument.createRange();
  mapped.selectNodeContents(content);
  const backward = selection.anchorNode === range.endContainer && selection.anchorOffset === range.endOffset;
  const start = backward ? focus : anchor;
  const end = backward ? anchor : focus;
  if (content.contains(start.node)) mapped.setStart(start.node, start.offset);
  else original.setStart(box, 0);
  if (content.contains(end.node)) mapped.setEnd(end.node, end.offset);
  else original.setEnd(box, box.childNodes.length);
  if (original.toString().replaceAll("\n", "") !== mapped.toString().replaceAll("\n", "")) return;
  return () => selection.setBaseAndExtent(anchor.node, anchor.offset, focus.node, focus.offset);
}
