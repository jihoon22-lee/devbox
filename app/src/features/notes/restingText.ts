export interface ReadingLine {
  at: number;
  text: string;
  heading?: string;
  pre?: boolean;
  callout?: { start: number; end: number };
}

/** One text node for each group of paragraphs. Keep the offsets of the
 * source blocks within it so selecting a word still selects just its block. */
interface Span {
  at: number;
  end: number;
  start: number;
  stop: number;
}
export interface ReadingText {
  value: string;
  offsets: Span[];
  heading?: string;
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
  const text = line.pre ? line.text : line.text.trim();
  return text.includes("&") ? text.replace(/&(?:lt|gt|amp|quot|nbsp|#39);/g, (entity) => entities[entity]!) : text;
}

/** The index holds no DOM references. Only sections with callouts keep
 * the original lines as well, to rebuild spans when a fold changes. */
export function groupLines(lines: ReadingLine[], next: number, visible?: Map<number, string>): ReadingText[] {
  const groups: ReadingText[] = [];
  let value = "";
  let offsets: Span[] = [];
  const flush = (heading?: string) => {
    if (!offsets.length) return;
    groups.push({ value, offsets, heading });
    value = "";
    offsets = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    if (line.heading) flush();
    if (value) value += "\n";
    const start = value.length;
    // DOM text from a dressed quote has already been decoded.
    value += visible?.get(line.at) ?? letters(line);
    const end = lines[i + 1]?.at ?? next;
    offsets.push({ at: line.at, end, start, stop: value.length });
    if (line.heading) flush(line.heading);
  }
  flush();
  return groups;
}

export function restingText(groups: ReadingText[]): Node[] {
  return groups.map(({ value, offsets, heading }) => {
    const node = document.createTextNode(value);
    spans.set(node, offsets);
    if (!heading) return node;
    // The scanner accepts only h1 through h6 here; links and controls
    // are installed by the sanitized, fully rendered version only.
    const element = document.createElement(heading);
    element.append(node);
    return element;
  });
}

export function restingSpan(node: Text, offset: number) {
  return spans.get(node)?.find(({ start, stop }) => start <= offset && offset <= stop);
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
