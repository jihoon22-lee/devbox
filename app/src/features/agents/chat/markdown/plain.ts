// An answer as words to be read aloud. The text comes from a tool: it is long, deep or broken as it likes.
import type { SyntaxNode } from "@lezer/common";
import { decodeHTMLStrict } from "entities";
import { lineCount } from "./codeLines";
import { FOLD_OVER } from "./cut";
import { DEPTH } from "./inline";
import { type Block, type Refs, read, name as refName, startOf } from "./read";

/** Enough for what is said of an answer. */
const READ = 4096;

/** Without the half of a character that was cut. */
const whole = (text: string) => text.replace(/[\ud800-\udbff]$/, "");

/** The words of `node` between `from` and `to`. */
function words(
  node: SyntaxNode,
  text: string,
  refs: Refs,
  depth: number,
  numberLists = false,
  from = node.from,
  to = node.to,
): string {
  let out = "";
  let at = from;
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (child.from < from || child.to > to) continue;
    out += text.slice(at, child.from) + element(child, text, refs, depth + 1, numberLists);
    at = child.to;
  }
  return out + text.slice(at, to);
}

/** The name of a link or an image. Without an address it stays as it was typed. */
function link(node: SyntaxNode, text: string, refs: Refs, depth: number): string {
  const [open, close, paren] = node.getChildren("LinkMark");
  const label = node.getChild("LinkLabel");
  if (!open || !close) return text.slice(node.from, node.to);
  const own = label && label.to - label.from > 2 ? label : { from: open.to - 1, to: close.from + 1 };
  if (!paren && !refs.has(refName(text.slice(own.from + 1, own.to - 1)))) return text.slice(node.from, node.to);
  const inner = words(node, text, refs, depth, false, open.to, close.from);
  if (node.name === "Link") return inner;
  return inner ? `이미지: ${inner}` : "이미지";
}

/** Like <ol>, count from the first marker even when every following line starts with "1)". */
function itemLines(items: SyntaxNode[], text: string, refs: Refs, depth: number, start?: number): string {
  const lines = items.map((item, index) => {
    const body = element(item, text, refs, depth + 1, true).trim();
    return start === undefined ? body : `${start + index}. ${body}`;
  });
  return lines.join("\n");
}

function element(node: SyntaxNode, text: string, refs: Refs, depth: number, numberLists = false): string {
  if (depth > DEPTH) return "";
  if (numberLists && node.name === "OrderedList")
    return itemLines(node.getChildren("ListItem"), text, refs, depth, startOf(node, text));
  switch (node.name) {
    case "FencedCode":
    case "CodeBlock":
      return " 코드 블록 ";
    case "Link":
    case "Image":
      return link(node, text, refs, depth);
    case "Escape":
      return text.slice(node.from + 1, node.to);
    case "Entity":
      return decodeHTMLStrict(text.slice(node.from, node.to));
    case "TaskMarker":
      return /x/i.test(text.slice(node.from, node.to)) ? "끝남" : "안 끝남";
    case "TableHeader":
    case "TableRow":
      return ` ${node
        .getChildren("TableCell")
        .map((cell) => words(cell, text, refs, depth))
        .join(", ")} `;
    case "Paragraph":
    case "Task":
    case "BulletList":
    case "OrderedList":
    case "ListItem":
    case "Blockquote":
    case "Table":
      return ` ${words(node, text, refs, depth, numberLists)} `;
    case "Emphasis":
    case "StrongEmphasis":
    case "Strikethrough":
    case "InlineCode":
    case "Autolink":
      return words(node, text, refs, depth);
    case "HardBreak":
    case "HorizontalRule":
    case "LinkReference":
    case "TableDelimiter":
      return " ";
    default:
      if (node.name.includes("Heading")) return ` ${words(node, text, refs, depth)} `;
      // The marks are not read. HTML and whatever else is unknown are the characters, as they are drawn.
      return node.name.endsWith("Mark") ? "" : text.slice(node.from, node.to);
  }
}

function said(block: Block): string {
  switch (block.kind) {
    case "code":
      return "코드 블록";
    case "text":
      return block.text;
    case "items":
      return block.items.map((item) => element(item, block.text, block.refs, 1)).join(" ");
    default:
      return element(block.node, block.text, block.refs, 0);
  }
}

/** The answer on one line and without its marks, at most `most` characters and then " …". */
export function plainText(markdown: string, most: number): string {
  const start = whole(markdown.slice(0, READ));
  const more = start.length < markdown.length;
  const text = read(start, more).blocks.map(said).join(" ").replace(/\s+/g, " ").trim();
  if (text.length <= most) return more ? `${text} …` : text;
  const end = text.lastIndexOf(" ", most);
  return `${end > 0 ? text.slice(0, end) : whole(text.slice(0, most))} …`;
}

interface Preview {
  heading?: { name: string; text: string };
  text: string;
}

const structured = new Set(["Link", "URL", "Autolink", "Image", "FencedCode", "CodeBlock", "Task"]);
const previews = new WeakMap<readonly Block[], Preview | null>();

/** Use the normal drawing for interactive content and nested structure that plain words would omit. */
function previewOf(chunk: readonly Block[]): Preview | null {
  const lines: string[] = [];
  let heading: Preview["heading"];
  for (const block of chunk) {
    // One that will be folded shows no line that then goes away.
    if (block.kind === "code") return lineCount(block.code, FOLD_OVER + 1) > FOLD_OVER ? null : { text: block.code };
    if (block.kind === "text") return { text: block.text };
    if (block.kind === "table" && block.rest) return null;
    const { text } = block;
    const node = block.kind === "items" ? block.list : block.node;
    // A file path is a button even without Markdown link syntax.
    if (/\.\w/.test(text.slice(node.from, node.to))) return null;
    let complex = false;
    let title = false;
    let depth = 0;
    node.cursor().iterate(
      (child) => {
        if (++depth > DEPTH || structured.has(child.name)) complex = true;
        if (child.name.includes("Heading")) {
          if (block !== chunk[0] || child.from !== node.from || child.name !== node.name) complex = true;
          else title = true;
        }
        if (complex) return false;
      },
      () => {
        depth--;
      },
    );
    if (complex) return null;
    if (block.kind === "items") {
      const start = node.name === "OrderedList" ? block.start : undefined;
      lines.push(itemLines(block.items, text, block.refs, 0, start));
    } else if (title) heading = { name: node.name, text: said(block).trim() };
    else lines.push(element(node, text, block.refs, 0, true).trim());
  }
  return { heading, text: lines.join("\n\n") };
}

/** An unchanged chunk can return without walking its syntax tree again. */
export function preview(chunk: readonly Block[]) {
  if (!previews.has(chunk)) previews.set(chunk, previewOf(chunk));
  return previews.get(chunk);
}
