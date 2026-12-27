import type { ReadingLine, Section } from "./readSections";

/** One text node for each group of paragraphs. Keep the offsets of the
 * source blocks within it so selecting a word still selects just its block. */
interface Span {
  at: number;
  end: number;
  start: number;
  stop: number;
}
const spans = new WeakMap<Text, Span[]>();
const entities: Record<string, string> = {
  "&lt;": "<",
  "&gt;": ">",
  "&amp;": "&",
  "&quot;": '"',
  "&nbsp;": "\u00a0",
  "&#39;": "'",
};
function letters(line: ReadingLine) {
  const text = line.text.trim();
  return text.includes("&") ? text.replace(/&(?:lt|gt|amp|quot|nbsp|#39);/g, (entity) => entities[entity]!) : text;
}

export function restingText(section: Section, next: Section | undefined): Node[] {
  const children: Node[] = [];
  let value = "";
  let offsets: Span[] = [];
  const flush = (heading?: string) => {
    if (!offsets.length) return;
    const node = document.createTextNode(value);
    spans.set(node, offsets);
    if (heading) {
      // The scanner accepts only h1 through h6 here; links and controls
      // are installed by the sanitized, fully rendered version only.
      const element = document.createElement(heading);
      element.append(node);
      children.push(element);
    } else children.push(node);
    value = "";
    offsets = [];
  };
  const { lines } = section;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    if (line.heading) flush();
    if (value) value += "\n";
    const start = value.length;
    value += letters(line);
    const end = lines[i + 1]?.at ?? next?.at ?? Number.POSITIVE_INFINITY;
    offsets.push({ at: line.at, end, start, stop: value.length });
    if (line.heading) flush(line.heading);
  }
  flush();
  return children;
}

export function selectedLines(node: Text, range: Range) {
  const saved = spans.get(node);
  if (!saved) return;
  const lo = node === range.startContainer ? range.startOffset : 0;
  const hi = node === range.endContainer ? range.endOffset : node.length;
  return saved.filter(
    ({ start, stop }) => stop > lo && start < hi && node.data.slice(Math.max(start, lo), Math.min(stop, hi)).trim(),
  );
}
