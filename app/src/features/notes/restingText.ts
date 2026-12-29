import type { ReadBlock } from "./readMarks";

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

function appendLine(group: ReadingText, at: number, end: number, text: string) {
  if (group.value) group.value += "\n";
  const start = group.value.length;
  group.value += text;
  group.offsets.push({ at, end, start, stop: group.value.length });
}

/** The index holds no DOM references. A heading is always a group of its own. */
export function groupLines(lines: ReadingLine[], next: number, visible?: Map<number, string>): ReadingText[] {
  const groups: ReadingText[] = [];
  let group: ReadingText | undefined;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    if (!group || line.heading) {
      group = { value: "", offsets: [], heading: line.heading };
      groups.push(group);
    }
    // DOM text from a dressed quote has already been decoded.
    appendLine(group, line.at, lines[i + 1]?.at ?? next, visible?.get(line.at) ?? letters(line));
    if (line.heading) group = undefined;
  }
  return groups;
}

/** A reader can change a fold without changing the shared, already decoded default. */
export function refoldText(groups: ReadingText[], visible: Map<number, string>): ReadingText[] {
  return groups.map((group) => {
    const changed = group.offsets.some(({ at, start, stop }) => {
      const label = visible.get(at);
      return label !== undefined && label !== group.value.slice(start, stop);
    });
    if (!changed) return group;
    const next: ReadingText = { value: "", offsets: [], heading: group.heading };
    for (const { at, end, start, stop } of group.offsets)
      appendLine(next, at, end, visible.get(at) ?? group.value.slice(start, stop));
    return next;
  });
}

/** append and replaceChildren insert strings as text without returning each leaf to JS. */
export function restingText(groups: readonly ReadingText[]): (string | HTMLElement)[] {
  return groups.map(({ value, heading }) => {
    if (!heading) return value;
    // The scanner accepts only h1 through h6 here; links and controls
    // are installed by the sanitized, fully rendered version only.
    const element = document.createElement(heading);
    element.append(value);
    return element;
  });
}

/** Each group has one direct child, at most 36 per section. Position
 * distinguishes equal headings or paragraphs without indexing their Text nodes. */
function spans(node: Text, mark: ReadBlock) {
  const heading = node.parentElement instanceof HTMLHeadingElement ? node.parentElement : undefined;
  const child = heading ?? node;
  if (child.parentElement !== mark.element) return [];
  let index = 0;
  for (let prev = child.previousSibling; prev; prev = prev.previousSibling) index++;
  const group = mark.resting?.[index];
  return group && group.heading === heading?.localName && group.value === node.data ? group.offsets : [];
}

export function restingSpan(node: Text, offset: number, mark: ReadBlock) {
  return spans(node, mark).find(({ start, stop }) => start < stop && start <= offset && offset <= stop);
}

export function selectedLines(node: Text, range: Range, mark: ReadBlock) {
  const saved = spans(node, mark);
  const lo = node === range.startContainer ? range.startOffset : 0;
  const hi = node === range.endContainer ? range.endOffset : node.length;
  return saved.filter(
    ({ start, stop }) => stop > lo && start < hi && node.data.slice(Math.max(start, lo), Math.min(stop, hi)).trim(),
  );
}
