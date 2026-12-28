import { liftMarks, type ReadBlock, visitBlock } from "./readMarks";
import type { Section } from "./readSections";
import { groupLines } from "./restingText";
import { sanitizePreview } from "./safeHtml";

const block = /^(?:blockquote|div|li|p|tr|td|th|hr|pre|h[1-6])$/;

/** Text of one source block, including any raw HTML siblings before the next mark. */
export function visibleText(
  rows: ReadBlock[],
  index: number,
  onText?: (node: Text, start: number, value: string) => void,
) {
  let text = "";
  let separate = false;
  const append = (value: string, node?: Text) => {
    if (!value) return;
    if (separate && text && !text.endsWith("\n")) text += "\n";
    if (node) onText?.(node, text.length, value);
    text += value;
    separate = false;
  };
  const visit = (node: Node, pre = false) => {
    if (node instanceof Text) {
      if (pre) return append(node.data, node);
      // Ignore line ends the writer adds between blocks and after a hard break.
      const value = node.previousSibling instanceof HTMLBRElement ? node.data.replace(/^\n/, "") : node.data;
      if (!value.includes("\n") || value.trim()) append(value, node);
      return;
    }
    if (!(node instanceof HTMLElement) || node.hidden || node.localName === "button") return;
    const boundary = block.test(node.localName);
    if (boundary) separate = true;
    if (node.localName === "br") append("\n");
    else if (node.localName === "hr") append("구분선");
    else if (node instanceof HTMLImageElement) append(node.alt.trim() || "그림");
    else if (node.classList.contains("mermaid-block")) append("다이어그램");
    else
      for (let child = node.firstChild; child; child = child.nextSibling) visit(child, pre || node.localName === "pre");
    if (boundary) separate = true;
  };
  visitBlock(rows, index, visit);
  return text;
}

/** Before first display, dress just the candidate blocks in an inert fragment.
 * On retirement, read the live buttons' effects without changing the shared default. */
export function restingCallouts(
  part: Section,
  html: string,
  decorate: (content: DocumentFragment) => void,
  shown?: ReadBlock[],
) {
  if (!part.callouts || (!shown && part.groups.length)) return part.groups;
  const { lines, next } = part.callouts;
  let rows = shown;
  if (!rows) {
    const quotes = lines.map(({ callout }) => (callout ? html.slice(callout.start, callout.end) : "")).join("");
    const content = sanitizePreview(quotes);
    rows = liftMarks(content);
    decorate(content);
    if (content.querySelector("[data-callout-fold]")) part.controls = true;
  }
  const visible = new Map<number, string>();
  for (const line of lines) if (line.callout) visible.set(line.at, "");
  for (const [i, row] of rows.entries()) {
    if (!visible.has(row.at)) continue;
    visible.set(row.at, visibleText(rows, i));
  }
  const groups = groupLines(lines, next, visible);
  if (!shown) part.groups = groups;
  return groups;
}
