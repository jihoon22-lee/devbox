import type { SyntaxNode } from "@lezer/common";
import { codeOffset } from "./markdown/codeLines";
import { inlineOffset } from "./markdown/inline";
import { preview } from "./markdown/plain";
import type { Block, Reading } from "./markdown/read";

// The rendered document owns this entry only while it is mounted. No selected text or parser
// object goes into the saved place, and detached DOM must not retain the answer.
const readings = new WeakMap<Element, Reading>();

export function bindReading(node: HTMLElement, reading: Reading) {
  readings.set(node, reading);
  return () => {
    readings.delete(node);
  };
}

/** Block keys are offsets in the original answer, including Markdown delimiters. */
export function sourceChunk({ chunks }: Reading, source: number): number {
  let lo = 0;
  let hi = chunks.length;
  while (lo + 1 < hi) {
    const mid = (lo + hi) >> 1;
    if (Number(chunks[mid]![0]!.key) <= source) lo = mid;
    else hi = mid;
  }
  return lo;
}

/** Neither this measurement nor the saved place changes the browser selection. */
function glyphBox(box: Element, offset: number) {
  const walker = box.ownerDocument.createTreeWalker(box, NodeFilter.SHOW_TEXT);
  let last: Text | undefined;
  let at = 0;
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    if (!node.length) continue;
    // A folded tail or a closing fence belongs at the last visible character.
    last = node;
    at = Math.min(offset, node.length - 1);
    if (offset < node.length) break;
    offset -= node.length;
  }
  if (!last) return;
  const range = box.ownerDocument.createRange();
  range.setStart(last, at);
  range.setEnd(last, at + 1);
  return range.getBoundingClientRect?.();
}

function glyph(box: Element, offset: number) {
  const rect = glyphBox(box, offset);
  return rect?.height ? rect.top : box.getBoundingClientRect().top;
}

/** During the first scroll into a skipped part Chromium may hit the span, not its text.
 * Find the first character on screen using actual glyphs in just this part. */
function firstVisible(part: HTMLElement, length: number, top: number) {
  let from = 0;
  let to = length;
  while (from < to) {
    const mid = (from + to) >> 1;
    const box = glyphBox(part, mid);
    if (!box?.height) return;
    if (box.bottom <= top) from = mid + 1;
    else to = mid;
  }
  return from;
}

/** Hit-test inside the viewport, but keep the line's distance from the original panel top. */
export function lineInSource(box: HTMLElement, source: HTMLElement) {
  const panel = box.getBoundingClientRect();
  const text = source.getBoundingClientRect();
  const view = box.ownerDocument.defaultView ?? window;
  const left = Math.max(0, panel.left, text.left);
  const right = Math.min(view.innerWidth, panel.right, text.right);
  const top = Math.max(0, panel.top);
  const bottom = Math.min(view.innerHeight, panel.bottom, text.bottom);
  if (left >= right || top >= bottom) return;
  const x = left + Math.min(1, (right - left) / 2);
  const y = top + Math.min(1, (bottom - top) / 2);
  if (y < text.top) return;
  const point = box.ownerDocument.caretPositionFromPoint?.(x, y);
  if (!point) return;
  const node = point.offsetNode;
  const part = (node instanceof Element ? node : node.parentElement)?.closest<HTMLElement>("[data-source-start]");
  if (!part || !source.contains(part)) return;
  const start = Number(part.dataset.sourceStart);
  const length = Number(part.dataset.sourceEnd) - start;
  let at: number | undefined;
  if (node instanceof Text) {
    const range = box.ownerDocument.createRange();
    range.selectNodeContents(part);
    range.setEnd(node, point.offset);
    at = range.toString().length;
  } else at = firstVisible(part, length, y);
  if (at === undefined || at >= length) return;
  return { source: start + at, offset: (panel.top - glyph(part, at)) / (box.currentCSSZoom || 1) };
}

function inCode(box: Element, offset: number) {
  const pre = box.querySelector("pre");
  return pre ? glyph(pre, offset) : box.getBoundingClientRect().top;
}

function rendered(box: HTMLElement, block: Block, at: number) {
  if (block.kind === "code") return inCode(box, at);
  if (block.kind === "table") {
    const rows = box.querySelector("table")?.rows;
    if (!rows) return glyph(box, at);
    // The first row is the heading. Never expand a folded table just to restore a place.
    let row = 1 + block.node.getChildren("TableRow").findLastIndex((line) => line.from <= at);
    if (block.rest && at > block.text.length) {
      for (let pos = 0; pos < at - block.text.length && row < rows.length; ) {
        row++;
        const end = block.rest.text.indexOf("\n", pos);
        if (end < 0) break;
        pos = end + 1;
      }
    }
    const tr = rows[Math.min(row, rows.length - 1)];
    if (tr) return glyph(tr, 0);
  }
  if (block.kind === "text") return glyph(box, at);
  let node = block.kind === "items" ? block.list : block.node;
  let element: Element = box;
  // Match the actual paragraph inside a list or quote. Its neighbours can have different
  // lengths and heights. Blocks.tsx draws no elements for the marker or a link definition.
  while (["OrderedList", "BulletList", "ListItem", "Blockquote"].includes(node.name)) {
    const children: SyntaxNode[] = [];
    for (let child = node.firstChild; child; child = child.nextSibling)
      if (!["QuoteMark", "ListMark", "LinkReference"].includes(child.name)) children.push(child);
    const index = Math.max(
      0,
      children.findLastIndex((item) => item.from <= at),
    );
    const child = children[index];
    const next = element.children[index];
    if (!child || !next) return glyph(element, 0);
    element = next;
    node = child;
  }
  if (node.name === "CodeBlock" || node.name === "FencedCode") return inCode(element, codeOffset(node, at));
  if (node.name === "Task") {
    // Only the task's own text, after the checkbox and space. Other blocks are siblings.
    const label = element.textContent?.slice(1) ?? "";
    return glyph(element, 1 + inlineOffset(node, block.text, block.refs, at, label));
  }
  return glyph(element, inlineOffset(node, block.text, block.refs, at, element.textContent ?? ""));
}

function skip(text: string, from: number, count: number, separator: string) {
  for (let n = 0; n < count; n++) {
    const at = text.indexOf(separator, from);
    if (at < 0) break;
    from = at + separator.length;
  }
  return from;
}

/** A distant part can still be a single searchable run when the source disappears. */
function pending(box: HTMLElement, index: number, blocks: readonly Block[], blockAt: number, at: number) {
  const text = box.textContent ?? "";
  const start = Number(box.dataset.chunkStarts?.split(",")[index - Number(box.dataset.chunk)] ?? 0);
  const block = blocks[blockAt]!;
  if (block.kind === "items") {
    const item = Math.max(
      0,
      block.items.findLastIndex((node) => node.from <= at),
    );
    return glyph(box, skip(text, start, item, "\n"));
  }
  if (block.kind === "text" || block.kind === "code") return glyph(box, start + at);
  const heading = blocks[0]?.kind === "node" && blocks[0].node.name.includes("Heading") && blockAt > 0;
  // Consecutive headings in the same run can have different lengths. Before its heading
  // element is restored the preview separates the title from the paragraph by a newline.
  const from = heading
    ? start + (preview(blocks)?.heading?.text.length ?? 0) + Number(box.hasAttribute("data-compact"))
    : start;
  return glyph(box, skip(text, from, blockAt - Number(heading), "\n\n"));
}

function rich(root: HTMLElement, reading: Reading, source: number) {
  const index = sourceChunk(reading, source);
  const blocks = reading.chunks[index];
  if (!blocks || source >= reading.text.length) return;
  const part = partFor(root, index);
  if (!part) return;
  const box = ([...part.children] as HTMLElement[]).findLast((node) => Number(node.dataset.chunk) <= index);
  if (!box) return;
  const i = Math.max(
    0,
    blocks.findLastIndex((block) => Number(block.key) <= source),
  );
  const block = blocks[i]!;
  const start = Number(block.key);
  const body = block.kind === "code" ? reading.text.indexOf("\n", start) + 1 : start;
  const at = Math.max(0, source - body);
  let y: number;
  if (box.hasAttribute("data-plain-chunk")) y = pending(box, index, blocks, i, at);
  else {
    const before = blocks.slice(0, i).filter((item) => item.kind !== "node" || item.node.name !== "LinkReference");
    const element = box.children[before.length] as HTMLElement | undefined;
    y = element ? rendered(element, block, at) : glyph(box, 0);
  }
  if (part.hasAttribute("data-pending-part")) {
    // Wrapped text can overflow the fixed box the observer watches. Bring the part into
    // view first so the next measurement can use the formatted line.
    const { top, bottom, height } = part.getBoundingClientRect();
    if (height && (y < top || y >= bottom)) return top;
  }
  return y;
}

const partFor = (root: Element, index: number) =>
  [...root.children].findLast((node) => Number((node.firstElementChild as HTMLElement)?.dataset.chunk) <= index);

/** A plain off-screen preview brings the part into view. Its formatted content determines the final line. */
export function sourcePending(row: HTMLElement, source: number) {
  const root = row.querySelector("[data-markdown]");
  const reading = root && readings.get(root);
  return !!root && !!reading && !!partFor(root, sourceChunk(reading, source))?.hasAttribute("data-pending-part");
}

/** Top of the saved character in the row, using the current layout, even as an answer gains formatting. */
export function sourceTop(row: HTMLElement, source: number) {
  const raw = row.querySelector<HTMLElement>("[data-source]");
  const root = row.querySelector<HTMLElement>("[data-markdown]");
  let y: number | undefined;
  if (raw) {
    const part = ([...raw.children] as HTMLElement[]).find((node) => Number(node.dataset.sourceEnd) > source);
    if (part) y = glyph(part, source - Number(part.dataset.sourceStart));
  } else if (root) {
    const reading = readings.get(root);
    if (reading) y = rich(root, reading, source);
  }
  if (y === undefined) return;
  const wrapper = row.closest<HTMLElement>("[data-index]") ?? row;
  return (y - wrapper.getBoundingClientRect().top) / (wrapper.currentCSSZoom || 1);
}
