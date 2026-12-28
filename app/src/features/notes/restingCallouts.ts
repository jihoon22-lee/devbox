import { liftMarks, type ReadBlock } from "./readMarks";
import type { Section } from "./readSections";
import { groupLines } from "./restingText";
import { sanitizePreview } from "./safeHtml";

const block = /^(?:blockquote|div|li|p|tr|td|th|hr|pre|h[1-6])$/;

// liftMarks wraps a top-level table in a horizontal scroller.
function outer({ element }: ReadBlock) {
  return element.parentElement?.hasAttribute("data-wide") ? element.parentElement : element;
}

/** Text of one source block, including any raw HTML siblings before the next mark. */
function visibleText(first: HTMLElement, end?: HTMLElement) {
  let text = "";
  let separate = false;
  const append = (value: string) => {
    if (!value) return;
    if (separate && text && !text.endsWith("\n")) text += "\n";
    text += value;
    separate = false;
  };
  const visit = (node: Node, pre = false) => {
    if (node instanceof Text) {
      if (pre) return append(node.data);
      // Ignore line ends the writer adds between blocks and after a hard break.
      const value = node.previousSibling instanceof HTMLBRElement ? node.data.replace(/^\n/, "") : node.data;
      if (!value.includes("\n") || value.trim()) append(value);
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
  for (let node: Node | null = first; node && node !== end; node = node.nextSibling) visit(node);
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
    const following = rows[i + 1];
    visible.set(row.at, visibleText(outer(row), following && outer(following)));
  }
  const groups = groupLines(lines, next, visible);
  if (!shown) part.groups = groups;
  return groups;
}
