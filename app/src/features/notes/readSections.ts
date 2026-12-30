import type { RenderedNote } from "../../rpc/gen/rpc";
import { groupLines, type ReadingLine, type ReadingText } from "./restingText";

export interface Section {
  at: number;
  start: number;
  end: number;
  height: number;
  groups: ReadingText[];
  controls?: boolean;
  tasks?: boolean;
  callouts?: { lines: ReadingLine[]; next: number };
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

function finish(part: Section, lines: ReadingLine[], next: number) {
  if (lines.some((line) => line.callout)) part.callouts = { lines, next };
  else part.groups = groupLines(lines, next);
}

/**
 * The daemon serializes HTML before sending it. Use its source marks only
 * at complete, top-level boundaries. Unbalanced or unusual HTML stays on
 * the single-fragment path. These indices never confer trust: every slice
 * still goes through the same inert browser sanitizer.
 */
function scan(html: string): Section[] | null {
  const parts: Section[] = [];
  const stack: string[] = [];
  let part: Section | undefined;
  let lines: ReadingLine[] = [];
  let line: ReadingLine | undefined;
  let marker = 0;
  let previous = -1,
    next = 0;
  while (next < html.length) {
    const start = html.indexOf("<", next);
    // A raw HTML block can end with text after its last tag. Keep that
    // text in the same source block and insert it only as text nodes.
    const end = start < 0 ? html.length : start;
    if (line && !line.callout && end > next) {
      const text = html.slice(next, end);
      // Only the actual callout renderer can tell how much of the quote is visible.
      if (
        stack.length >= 2 &&
        stack[stack.length - 1] === "p" &&
        stack[stack.length - 2] === "blockquote" &&
        /^[ \t]{0,4}\[!/.test(text)
      ) {
        line.text = "";
        line.callout = { start: marker, end: html.length };
      } else if (!line.pre || !text.includes("\n") || stack.includes("pre") || text.trim()) line.text += text;
    }
    if (start < 0) break;
    const closing = html[start + 1] === "/";
    const from = start + (closing ? 2 : 1);
    if (closing) {
      // The opener already passed the name checks. Only an exact </name>
      // can skip parsing the tag again, including its attribute checks.
      const open = stack[stack.length - 1];
      if (open && html[from + open.length] === ">" && html.startsWith(open, from)) {
        stack.pop();
        next = from + open.length + 1;
        continue;
      }
    } else if (html.startsWith(MARK, start)) {
      // Raw HTML can nest a source marker or move it inside a table.
      // Only the full DOM knows the actual selection boundaries then.
      if (stack.length) return null;
      if (line?.callout) line.callout.end = start;
      marker = start;
      const close = html.indexOf(END, start + MARK.length);
      if (close < 0 || close - start > MARK.length + 10) return null;
      const at = Number(html.slice(start + MARK.length, close));
      if (!Number.isSafeInteger(at) || at <= previous) return null;
      previous = at;
      next = close + END.length;
      if (!part || lines.length >= 36 || start - part.start >= 24 * 1024) {
        if (part) {
          part.end = start;
          finish(part, lines, at);
          lines = [];
        }
        part = { at, start: parts.length ? start : 0, end: html.length, height: 0, groups: [] };
        parts.push(part);
      }
      line = { at, text: "" };
      lines.push(line);
      part.height += 28;
      continue;
    }
    // Check [a-z][a-z0-9-]* while finding the end of the name.
    let to = from;
    for (; to < html.length; to++) {
      const code = html.charCodeAt(to);
      if (code >= 97 && code <= 122) continue;
      if (to > from && (code === 45 || (code >= 48 && code <= 57))) continue;
      break;
    }
    const delimiter = html[to];
    if (to === from || (delimiter !== ">" && delimiter !== " " && delimiter !== "/")) return null;
    const tag = html.slice(from, to);
    if (WHOLE.has(tag)) return null;
    // Ammonia serializes attributes in double quotes. Skip a '>' in a quoted title.
    for (; to < html.length && html[to] !== ">"; to++) {
      if (html[to] === '"') {
        to = html.indexOf('"', to + 1);
        if (to < 0) return null;
      } else if (html[to] === "'" || html[to] === "<") return null;
    }
    if (to >= html.length) return null;
    next = to + 1;
    if (closing) {
      if (stack.pop() !== tag) return null;
    } else {
      // A database slot is mounted in the full document. Quoted markup or
      // a description of the language in a large note is still ordinary text.
      if (tag === "code") {
        const names = / class="([^"]*)"/.exec(html.slice(start, next))?.[1];
        // The browser decodes the serializer's non-breaking spaces before safeHtml splits the class list.
        if (names?.split(/\s+|&nbsp;/).includes("language-devbox-db")) return null;
      }
      if (line && !stack.length && /^h[1-6]$/.test(tag)) line.heading = tag;
      if (line && !line.callout) {
        if (tag === "pre" && !line.pre) {
          // Trim the writer's spacing around the mark and any outer quote, never the code.
          line.text = line.text.trim();
          line.pre = true;
        }
        if (BREAK.has(tag) && line.text) {
          line.text += "\n";
          // The daemon writes one formatting LF after a break. Inside pre it belongs to the text.
          if (tag === "br" && html[next] === "\n" && !stack.includes("pre")) next++;
        }
        // Give visual blocks a selectable span even when this is the only
        // block in the section. Never copy diagram source into the preview.
        if (tag === "div" && / class="mermaid-block"/.test(html.slice(start, next))) line.text += "다이어그램";
        if (tag === "hr") line.text += "구분선";
        if (tag === "img") {
          const label = / alt="([^"]*)"/.exec(html.slice(start, next))?.[1];
          line.text += label?.replaceAll("&nbsp;", " ").trim() ? label : "그림";
        }
      }
      if (part) {
        // Only keyboard destinations need an off-screen tab stop. Link attributes
        // and check marks still go through the sanitizer when they come on screen.
        if ((tag === "a" && / (?:href|data-wiki)="/.test(html.slice(start, next))) || tag === "summary")
          part.controls = true;
        if (tag === "span" && html.startsWith('<span data-task="', start)) part.tasks = true;
        if (tag === "tr" || tag === "li" || tag === "br") part.height += 22;
        if (tag === "pre" || tag === "blockquote") part.height += 48;
        if (tag === "img") part.height += 70;
      }
      if (!VOID.has(tag)) stack.push(tag);
    }
  }
  if (stack.length || parts.length < 5) return null;
  finish(parts.at(-1)!, lines, Number.POSITIVE_INFINITY);
  return parts;
}

export function sections(result: RenderedNote) {
  if (result.html.length < MIN_HTML) return null;
  if (!layouts.has(result)) layouts.set(result, result.html.includes(MARK) ? scan(result.html) : null);
  return layouts.get(result);
}
