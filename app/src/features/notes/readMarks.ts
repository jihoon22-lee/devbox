/** What `notes.render` says about the blocks of a note, taken out of the page and handed on. */

import type { Text as Doc } from "@codemirror/state";
import { bySource } from "./blockIndex";
import { type ReadingText, selectedLines } from "./restingText";

/** A top-level block of the note: where its source begins and what shows it. */
export interface ReadBlock {
  at: number;
  element: HTMLElement;
  /** Groups displayed by this reader while the section is off screen. */
  resting?: readonly ReadingText[];
}

const NAME_CHARS = 80;
/** What begins below the first line of an item. */
const BLOCKS = "br, ul, ol, p, pre, table, blockquote, div, hr, h1, h2, h3, h4, h5, h6, details";

/** The first line of the item after its box, as it reads. */
function firstLine(mark: Element): string {
  let text = "";
  const read = (node: Node): boolean => {
    if (node instanceof Element && node.matches(BLOCKS)) return false;
    if (node instanceof Text) text += node.data;
    return [...node.childNodes].every(read);
  };
  for (let node = mark.nextSibling; node && read(node); node = node.nextSibling);
  return [...text.replace(/\s+/g, " ").trim()].slice(0, NAME_CHARS).join("");
}

function box(mark: HTMLElement): HTMLInputElement {
  const [at = "", done] = (mark.dataset.task ?? "").split(":");
  const input = mark.ownerDocument.createElement("input");
  input.type = "checkbox";
  input.defaultChecked = done === "1";
  input.dataset.task = at;
  input.setAttribute("aria-label", firstLine(mark) || "할 일");
  return input;
}

/** A wide table scrolls by itself. */
function wrapTable(table: HTMLTableElement): void {
  const around = table.ownerDocument.createElement("div");
  around.dataset.wide = "";
  table.replaceWith(around);
  around.append(table);
}

/** Sanitizing a raw HTML block can leave its first letters without an element to measure. */
function leadingText(mark: HTMLElement) {
  // A mark before a closing tag is inside the element, but its text can be outside.
  for (let edge: HTMLElement | null = mark; edge; edge = edge.parentElement) {
    for (let node = edge.nextSibling; node; node = node.nextSibling) {
      if (node instanceof Element) return;
      if (!(node instanceof Text) || !node.data.trim()) continue;
      const span = node.ownerDocument.createElement("span");
      node.replaceWith(span);
      span.append(node);
      return span;
    }
  }
}

/**
 * Takes the marks out of a sanitized fragment and makes the check boxes. The blocks come in the order of
 * the page: in a raw `<table>` the marks were moved ahead of it, so `at` does not grow with them. HTML
 * without marks, a project file, stays as it is.
 */
export function liftMarks(root: DocumentFragment): ReadBlock[] {
  const blocks: ReadBlock[] = [];
  let at: number | undefined;
  for (const element of root.querySelectorAll<HTMLElement>("*")) {
    if (element.matches("span[data-at]")) {
      at = Number(element.dataset.at);
      // The renderer writes a line end after each.
      const { nextSibling } = element;
      if (nextSibling instanceof Text && nextSibling.data.startsWith("\n")) nextSibling.deleteData(0, 1);
      const text = leadingText(element);
      element.remove();
      if (text) {
        blocks.push({ at, element: text });
        at = undefined;
      }
    } else if (at !== undefined && !element.matches("span[data-task]")) {
      blocks.push({ at, element });
      at = undefined;
    }
  }
  for (const mark of root.querySelectorAll<HTMLElement>("span[data-task]")) mark.replaceWith(box(mark));
  if (blocks.length)
    for (const table of root.querySelectorAll("table")) if (!table.parentElement?.closest("table")) wrapTable(table);
  return blocks;
}

function outer({ element }: ReadBlock) {
  return element.parentElement?.hasAttribute("data-wide") ? element.parentElement : element;
}

/** A top-level source mark can introduce several raw HTML siblings. */
export function visitBlock(rows: readonly ReadBlock[], index: number, visit: (node: Node) => void) {
  const following = rows[index + 1];
  const end = following && outer(following);
  for (let node: Node | null = outer(rows[index]!); node && node !== end; node = node.nextSibling) visit(node);
}

/** Whether a letter of `node` is inside `range`. An end before its first letter takes none. */
function picked(node: Node, range: Range): boolean {
  if (!range.intersectsNode(node)) return false;
  if (!(node instanceof Text)) return true;
  const from = node === range.startContainer ? range.startOffset : 0;
  const to = node === range.endContainer ? range.endOffset : node.length;
  return !!node.data.slice(from, to).trim();
}

/**
 * The source of the blocks that hold what is selected in `root`, from the first to the last of them;
 * `doc` is the text that was drawn. Empty when nothing is. HTML without marks gives no places: then the
 * selected text as it reads.
 */
export function pickedBlocks(root: HTMLElement, blocks: readonly ReadBlock[], doc: Doc): string {
  const selection = root.ownerDocument.getSelection();
  if (!selection || selection.isCollapsed || !selection.rangeCount) return "";
  const range = selection.getRangeAt(0);
  if (!range.intersectsNode(root)) return "";
  if (!blocks.length) {
    const inside = range.cloneRange();
    if (!root.contains(range.startContainer)) inside.setStart(root, 0);
    if (!root.contains(range.endContainer)) inside.setEnd(root, root.childNodes.length);
    // The selection sets blocks and cells apart, the range has only the letters of the page.
    const text = root.contains(range.commonAncestorContainer) ? selection.toString() : inside.toString();
    return text.trim() ? text : "";
  }
  const starts = new Map<Node, ReadBlock>();
  // Walk the page backwards so each raw block stops at the next marked sibling,
  // even with other marks nested inside its elements or moved around a table.
  for (let i = blocks.length - 1; i >= 0; i--) {
    const row = blocks[i]!;
    const head = outer(row);
    starts.set(head, row);
    if (head.hasAttribute("data-reading-section")) continue;
    for (let node = head.nextSibling; node && !starts.has(node); node = node.nextSibling) starts.set(node, row);
  }
  const nodes = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, (node) => {
    if (node instanceof Text || node instanceof HTMLImageElement || node instanceof HTMLHRElement)
      return NodeFilter.FILTER_ACCEPT;
    // A pending diagram has no letters yet. For an endpoint inside an
    // already drawn diagram, let its selected text decide as usual.
    if (
      node instanceof HTMLDivElement &&
      node.classList.contains("mermaid-block") &&
      !node.contains(range.startContainer) &&
      !node.contains(range.endContainer)
    )
      return NodeFilter.FILTER_ACCEPT;
    return NodeFilter.FILTER_SKIP;
  });
  let from = Number.POSITIVE_INFINITY;
  let last = -1;
  let restingEnd = -1;
  while (nodes.nextNode()) {
    const target = nodes.currentNode;
    if (!picked(target, range)) continue;
    let node: Node | null = target;
    while (node && !starts.has(node)) node = node.parentNode;
    if (!node) continue;
    const block = starts.get(node)!;
    if (block.resting && target instanceof Text) {
      for (const span of selectedLines(target, range, block)) {
        from = Math.min(from, span.at);
        restingEnd = Math.max(restingEnd, span.end);
      }
      continue;
    }
    from = Math.min(from, block.at);
    last = Math.max(last, block.at);
  }
  if (last < 0 && restingEnd < 0) return "";
  // In a raw table the marks do not come in the order of the text.
  const shownEnd = last < 0 ? -1 : (bySource(blocks).next(last) ?? doc.length);
  const end = Math.min(doc.length, Math.max(shownEnd, restingEnd));
  const source = doc.sliceString(from, end);
  // Without the blank lines behind the last block. Spaces at the end of its last line are the note's.
  const below = source.indexOf("\n", source.trimEnd().length);
  return below < 0 ? source : source.slice(0, below);
}
