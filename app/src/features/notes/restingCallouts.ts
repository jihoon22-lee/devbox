import type { dressCallouts } from "./dressCallouts";
import { liftMarks, type ReadBlock, visitBlock } from "./readMarks";
import type { Section } from "./readSections";
import { groupLines, refoldText } from "./restingText";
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

export type QuotePreviews = Map<string, { labels: string[]; fold: boolean }>;

// Compare the entire sequence of quotes, excluding only their own source
// offsets. A foreign marker or unusual encoding keeps the uncached path.
function previewKey(slices: string[], offsets: number[]) {
  const bodies: string[] = [];
  for (const [i, slice] of slices.entries()) {
    const mark = `<span data-at="${offsets[i]}"></span>`;
    const body = slice.slice(mark.length);
    if (!slice.startsWith(mark) || /data-at/i.test(body)) return;
    bodies.push(body);
  }
  return JSON.stringify(bodies);
}

function saveDefault(part: Section, visible: Map<number, string>) {
  const source = part.callouts!;
  part.groups = groupLines(source.lines, source.next, visible);
  // Ordinary text and its source spans now live in the groups. Only quotes can change on retirement.
  source.lines = source.lines.filter((line) => line.callout);
  return part.groups;
}

/** Before first display, dress just the candidate blocks in an inert fragment.
 * On retirement, read the live buttons' effects without changing the shared default. */
export function restingCallouts(
  part: Section,
  html: string,
  decorate: typeof dressCallouts,
  shown?: ReadBlock[],
  previews?: QuotePreviews,
) {
  if (!part.callouts || (!shown && part.groups.length)) return part.groups;
  const { lines, next } = part.callouts;
  let rows = shown;
  const offsets: number[] = [];
  const slices: string[] = [];
  for (const { at, callout } of lines) {
    if (!callout) continue;
    offsets.push(at);
    if (!shown) slices.push(html.slice(callout.start, callout.end));
  }
  let key: string | undefined;
  let fold = false;
  if (!rows) {
    const quotes = slices.join("");
    key = previews && quotes.length <= 4096 ? previewKey(slices, offsets) : undefined;
    const saved = key ? previews?.get(key) : undefined;
    if (saved) {
      if (saved.fold) part.controls = true;
      // Rebuild the source spans even when every visible label is identical.
      const visible = new Map(offsets.map((at, i) => [at, saved.labels[i]!]));
      return saveDefault(part, visible);
    }
    const content = sanitizePreview(quotes);
    rows = liftMarks(content);
    decorate(content, "text");
    fold = !!content.querySelector("[data-callout-fold]");
    if (fold) part.controls = true;
  }
  const visible = new Map<number, string>();
  for (const at of offsets) visible.set(at, "");
  for (const [i, row] of rows.entries()) {
    if (!visible.has(row.at)) continue;
    visible.set(row.at, visibleText(rows, i));
  }
  if (
    previews &&
    key &&
    previews.size < 32 &&
    rows.length === offsets.length &&
    rows.every((row, i) => row.at === offsets[i])
  ) {
    previews.set(key, { labels: offsets.map((at) => visible.get(at)!), fold });
  }
  if (!shown) return saveDefault(part, visible);
  // A section shown on the first screen may never have needed its default yet.
  return part.groups.length ? refoldText(part.groups, visible) : groupLines(lines, next, visible);
}
