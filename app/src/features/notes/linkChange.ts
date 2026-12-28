import { markdownLanguage } from "@codemirror/lang-markdown";
import type { ChangeSpec, EditorState } from "@codemirror/state";
import { placed } from "./editor/touch";
import { frontEnd } from "./markdown/front";

const BLOCKS = new Set([
  "FencedCode",
  "CodeBlock",
  "Table",
  "HTMLBlock",
  "CommentBlock",
  "ProcessingInstructionBlock",
  "LinkReference",
]);
const HTML_BLOCKS = new Set(["HTMLBlock", "CommentBlock", "ProcessingInstructionBlock"]);
const MARKED = /^(ATXHeading|SetextHeading)\d$|^(BulletList|OrderedList|Blockquote)$/;
/** The marks a line of a heading, a list or a quote begins with, a task box among them. */
const MARKS = /^[ \t]*(?:(?:(?:#{1,6}|[-+*]|\d{1,9}[.)])(?:[ \t]+|$)(?:\[[ xX]\](?:[ \t]+|$))?|>[ \t]*)[ \t]*)*/;
const INLINE = new Set(["InlineCode", "Link", "Image", "Autolink", "URL"]);
/** The HTML blocks that a blank line does not end: what starts one and what ends it. */
const OPEN_HTML: [RegExp, RegExp][] = [
  [/^<(script|pre|style|textarea)\b/i, /<\/(script|pre|style|textarea)>/i],
  [/^<!--/, /-->/],
  [/^<\?/, /\?>/],
  [/^<!\[CDATA\[/, /\]\]>/],
  [/^<![A-Za-z]/, />/],
];

/**
 * Where a link or a picture goes. With no cursor placed: a paragraph of its own at the end.
 * In code, front matter, a table or HTML, or before its first character: below that block, after a
 * blank line. So too before a heading, a list or a quote, or inside its marks. In inline code or a
 * link: after it. In a fence that is never closed: before its opening line. Else at the cursor.
 * Selected text stays.
 */
export function linkChange(state: EditorState, link: string): ChangeSpec {
  const { doc } = state;
  const { main } = state.selection;
  const unplaced = state.field(placed, false) === false;
  const at = unplaced ? doc.length : main.to;
  const text = doc.toString();
  const lineBlank = (number: number) => number < 1 || number > doc.lines || !doc.line(number).text.trim();
  const below = (end: number) => {
    const line = doc.lineAt(end);
    return { from: line.to, insert: `\n\n${link}${lineBlank(line.number + 1) ? "" : "\n"}` };
  };
  const before = (start: number) => {
    const line = doc.lineAt(start);
    return { from: line.from, insert: `${lineBlank(line.number - 1) ? "" : "\n"}${link}\n\n` };
  };
  const front = frontEnd(doc);
  if (front && (at < front || (at === front && text[front - 1] !== "\n"))) return below(Math.max(front - 1, 0));

  // Parsed apart from the editor: its language has no tables and may not have reached the cursor.
  const tree = markdownLanguage.parser.parse(text.slice(front));
  const blocks: ChangeSpec[] = [];
  let inline: number | undefined;
  tree.iterate({
    enter: (node) => {
      if (blocks.length) return false;
      const from = node.from + front;
      let to = node.to + front;
      if (INLINE.has(node.name) && from < at && at < to) inline ??= to;
      if (!BLOCKS.has(node.name) || at < doc.lineAt(from).from) return;
      while (to > from && text[to - 1] === "\n") to -= 1;
      let top = node.node;
      while (top.parent && top.parent.name !== "Document") top = top.parent;
      const source = text.slice(from, to).trimStart();
      const open =
        top.from === node.from &&
        ((node.name === "FencedCode" && node.node.getChildren("CodeMark").length < 2) ||
          (HTML_BLOCKS.has(node.name) && OPEN_HTML.some(([start, end]) => start.test(source) && !end.test(source))));
      if (open) blocks.push(before(from));
      else if (at <= to) {
        let end = top.to + front;
        while (end > from && text[end - 1] === "\n") end -= 1;
        blocks.push(below(end));
      }
    },
  });
  if (blocks[0]) return blocks[0];
  if (unplaced) {
    // The line break after the closing --- belongs to the protected row properties.
    const first = doc.lineAt(front).number;
    let last = doc.lines;
    while (last >= first && lineBlank(last)) last -= 1;
    return last >= first ? { from: doc.line(last).to, insert: `\n\n${link}` } : { from: front, insert: link };
  }

  // A heading, a list or a quote is never broken: its marks stay at the start of their lines.
  const here = doc.lineAt(at);
  const marks = MARKS.exec(here.text)?.[0] ?? "";
  // A mark that needs a space after it is not yet done at its own end (`-¦`).
  const inMarks = at - here.from < marks.length || (at - here.from === marks.length && /[#\-+*.)\]]$/.test(marks));
  for (let block = tree.topNode.firstChild; block; block = block.nextSibling) {
    const from = block.from + front;
    let end = block.to + front;
    while (end > from && text[end - 1] === "\n") end -= 1;
    if (!MARKED.test(block.name) || at < doc.lineAt(from).from || at > end) continue;
    const underline = block.name.startsWith("Setext") && here.number === doc.lineAt(end).number;
    if (at <= from || inMarks || underline) return below(end);
  }

  let to = inline ?? at;
  const line = doc.lineAt(to);
  for (const wiki of line.text.matchAll(/!?\[\[[^\]\n]*\]\]/g)) {
    const start = line.from + wiki.index;
    if (start < to && to < start + wiki[0].length) to = start + wiki[0].length;
  }
  // `!` or `\` right before would make the link a picture or plain text.
  return { from: to, insert: /[!\\]$/.test(text.slice(0, to)) ? ` ${link}` : link };
}
