import type { RenderedNote } from "../../rpc/gen/rpc";
import { groupLines, type ReadingLine, type ReadingText } from "./restingText";

export interface Section {
  at: number;
  start: number;
  end: number;
  height: number;
  groups: ReadingText[];
  controls?: boolean;
}
const layouts = new WeakMap<RenderedNote, Section[] | null>();
const VOID = new Set(["br", "hr", "img", "wbr", "col", "input", "source", "area", "meta", "link", "embed", "track"]);
const WHOLE = new Set([
  "script",
  "style",
  "title",
  "textarea",
  "noscript",
  "template",
  "xmp",
  "svg",
  "math",
  "iframe",
  "object",
  "form",
  "button",
  "select",
  // Native disclosure state and its hidden body belong to the same DOM node.
  "details",
]);
const BREAK = new Set(["br", "li", "p", "tr", "td", "th", "hr", "pre", "div"]);
// Compact notes with tables and tasks can have hundreds of blocks well
// below 96 KiB. The minimum section count below filters out short pages.
const MIN_HTML = 16 * 1024;
const MARK = '<span data-at="';
const END = '"></span>';

/**
 * The daemon serializes HTML before sending it. Use its source marks only
 * at complete, top-level boundaries. Unbalanced or unusual HTML stays on
 * the single-fragment path. These indices never confer trust: every slice
 * still goes through the same inert browser sanitizer.
 */
function scan(html: string): Section[] | null {
  const parts: Section[] = [];
  const stack: string[] = [];
  let lines: ReadingLine[] = [];
  let line: ReadingLine | undefined;
  let previous = -1,
    next = 0;
  while (next < html.length) {
    const start = html.indexOf("<", next);
    if (start < 0) break;
    // Only letters between tags are kept in an off-screen block. They
    // are installed as Text nodes, never parsed as markup or attributes.
    if (line && start > next) {
      const text = html.slice(next, start);
      line.text += text;
      // A folded callout acquires a button once the quoted text is dressed.
      if (stack.at(-2) === "blockquote" && stack.at(-1) === "p" && /^[ \t]*\[![^\]\n]+\][+-]/.test(text))
        parts.at(-1)!.controls = true;
    }
    if (html.startsWith(MARK, start)) {
      // Raw HTML can nest a source marker or move it inside a table.
      // Only the full DOM knows the actual selection boundaries then.
      if (stack.length) return null;
      const close = html.indexOf(END, start + MARK.length);
      if (close < 0 || close - start > MARK.length + 10) return null;
      const at = Number(html.slice(start + MARK.length, close));
      if (!Number.isSafeInteger(at) || at <= previous) return null;
      previous = at;
      next = close + END.length;
      const prior = parts.at(-1);
      if (!prior || lines.length >= 36 || start - prior.start >= 24 * 1024) {
        if (prior) {
          prior.end = start;
          prior.groups = groupLines(lines, at);
          lines = [];
        }
        parts.push({ at, start: prior ? start : 0, end: html.length, height: 0, groups: [] });
      }
      line = { at, text: "" };
      lines.push(line);
      parts.at(-1)!.height += 28;
      continue;
    }
    const closing = html[start + 1] === "/";
    const from = start + (closing ? 2 : 1);
    let to = from;
    while (to < html.length && html[to] !== ">" && html[to] !== " " && html[to] !== "/") to++;
    const tag = html.slice(from, to);
    if (!/^[a-z][a-z0-9-]*$/.test(tag) || WHOLE.has(tag)) return null;
    // Ammonia serializes attributes in double quotes. Skip a '>' in a quoted title.
    for (; to < html.length && html[to] !== ">"; to++) {
      if (html[to] === '"') {
        to = html.indexOf('"', to + 1);
        if (to < 0) return null;
      } else if (html[to] === "'" || html[to] === "<") return null;
    }
    if (to >= html.length) return null;
    next = to + 1;
    const part = parts.at(-1);
    if (closing) {
      if (stack.pop() !== tag) return null;
    } else {
      if (line && !stack.length && /^h[1-6]$/.test(tag)) line.heading = tag;
      if (line && BREAK.has(tag) && line.text) line.text += "\n";
      // Give visual blocks a selectable span even when this is the only
      // block in the section. Never copy diagram source into the preview.
      if (line && tag === "div" && / class="mermaid-block"/.test(html.slice(start, next))) line.text += "다이어그램";
      if (line && tag === "hr") line.text += "구분선";
      if (line && tag === "img") {
        const label = / alt="([^"]*)"/.exec(html.slice(start, next))?.[1];
        line.text += label?.replaceAll("&nbsp;", " ").trim() ? label : "그림";
      }
      if (part) {
        // Only keyboard destinations need an off-screen tab stop. Link attributes
        // and check marks still go through the sanitizer when they come on screen.
        if (
          (tag === "a" && / (?:href|data-wiki)="/.test(html.slice(start, next))) ||
          (tag === "span" && html.startsWith('<span data-task="', start)) ||
          tag === "summary"
        )
          part.controls = true;
        if (tag === "tr" || tag === "li" || tag === "br") part.height += 22;
        if (tag === "pre" || tag === "blockquote") part.height += 48;
        if (tag === "img") part.height += 70;
      }
      if (!VOID.has(tag)) stack.push(tag);
    }
  }
  if (stack.length || parts.length < 5) return null;
  parts.at(-1)!.groups = groupLines(lines, Number.POSITIVE_INFINITY);
  return parts;
}

export function sections(result: RenderedNote) {
  if (result.html.length < MIN_HTML || !result.html.includes(MARK) || result.html.includes("language-devbox-db"))
    return null;
  if (!layouts.has(result)) layouts.set(result, scan(result.html));
  return layouts.get(result);
}
