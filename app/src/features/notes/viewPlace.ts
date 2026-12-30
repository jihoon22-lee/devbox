/** Where a note is looked at, so that another view of it can show the same line at the same height. */
import { ChangeSet, type SelectionRange, type StateEffect, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { activeEditors } from "../documents/editorStates";
import { editorText } from "../documents/editorText";
import { outsideChanges } from "../documents/outsideText";
import { bySource } from "./blockIndex";
import { restoredLetter, sourceCursor } from "./editor/restoredLetter";
import { cellPlace, enterTableAt } from "./editor/table/keys";
import type { ReadBlock } from "./readMarks";

/** The top of the letter at `pos` is `y` screen pixels below the top of the view; negative when above it. */
export interface SeenPlace {
  pos: number;
  y: number;
}

/** A place of one document in the text it had. */
export interface KeptPlace {
  docId: string;
  text: string;
  place: SeenPlace;
}

/** The editor stays mounted while reading. An old drawing can still be
 * visible during a change, so only borrow its line index for the exact text. */
export function linesOf(text: string, docId?: string): Text {
  const state = docId ? activeEditors.get(docId)?.state : undefined;
  return state && state.doc.length === text.length && editorText(state) === text
    ? state.doc
    : Text.of(text.split(/\r\n?|\n/));
}

/** Where a position of the text `from` is in the text `to`. */
export function movedPos(pos: number, from: string, to: string): number {
  if (from === to) return pos;
  return ChangeSet.of(outsideChanges(from, to), from.length).mapPos(Math.min(pos, from.length), 1);
}

/** The place in the text the document has by now; nothing for another document. */
export function placeNow(kept: KeptPlace | undefined, docId: string | undefined, text: string): SeenPlace | undefined {
  if (!kept || kept.docId !== docId) return undefined;
  return { ...kept.place, pos: movedPos(kept.place.pos, kept.text, text) };
}

/** A place this close to where it was put has not been moved. Browsers round scroll offsets. */
const SAME = 1.5;

/** The place a view was last put at: it is given again until the user moves, so that going there and back does not creep. */
export interface PlacedLetter {
  place: SeenPlace;
  /** Where the letter ended up: at the ends of a note the asked height is not reached. */
  seen: number;
}
const inEditor = new WeakMap<EditorView, PlacedLetter & { doc: Text; head: number }>();
const inPage = new WeakMap<HTMLElement, PlacedLetter & { blocks: readonly ReadBlock[] }>();

/** The letter, not its line: a heading has room above it. */
function topIn(view: EditorView, pos: number, letter = view.coordsAtPos(pos)): number {
  const top = letter?.top ?? view.lineBlockAt(pos).top + view.documentTop;
  return top - view.scrollDOM.getBoundingClientRect().top;
}

/** The cursor when its line is seen whole, else the first line that begins in view. */
export function editorPlace(view: EditorView): SeenPlace {
  const cell = cellPlace(view);
  if (cell) return cell;
  const { doc, selection } = view.state;
  const { head } = selection.main;
  const box = view.scrollDOM.getBoundingClientRect();
  if (!box.height) return { pos: head, y: 0 };
  const put = inEditor.get(view);
  if (put && put.doc === doc && put.head === head && Math.abs(topIn(view, put.place.pos) - put.seen) <= SAME)
    return put.place;
  const cursor = view.coordsAtPos(head);
  if (cursor && cursor.top >= box.top && cursor.bottom <= box.bottom) return { pos: head, y: cursor.top - box.top };
  const top = view.lineBlockAtHeight(box.top - view.documentTop);
  const begins = top.top + view.documentTop >= box.top - 1;
  const pos = begins || top.to >= doc.length ? top.from : top.to + 1;
  const y = topIn(view, pos);
  if (y < box.height) return { pos, y };
  // One line fills the view.
  const inside = view.posAtCoords({ x: view.contentDOM.getBoundingClientRect().left + 1, y: box.top + 1 }, false);
  return { pos: inside, y: topIn(view, inside) };
}

export function placeEffect(place: SeenPlace, source?: EditorView): StateEffect<unknown> {
  // Screen pixels are right also when the interface is zoomed.
  let target: number | SelectionRange = place.pos;
  if (source && source.scaleY !== 1) {
    const letter = source.coordsAtPos(place.pos);
    if (letter && Math.abs(topIn(source, place.pos, letter) - place.y) <= SAME) target = sourceCursor(source, place);
  }
  return EditorView.scrollIntoView(target, { y: "start", yMargin: place.y });
}

/** The editor was just put at `place`. */
export function keepPlace(view: EditorView, place: SeenPlace, focus = false): void {
  if (enterTableAt(view, place.pos) || !view.scrollDOM.clientHeight) return;
  const { doc, selection } = view.state;
  const letter = view.coordsAtPos(place.pos);
  const seen = topIn(view, place.pos, letter);
  const put = { place, seen, doc, head: selection.main.head };
  inEditor.set(view, put);
  const restore = view.plugin(restoredLetter);
  if (!restore) return;
  if (Math.abs(seen - place.y) > SAME) {
    // A widget can be shorter than its source until its rows load. Follow only a real cursor
    // stopped at the limit in the direction it still needs to scroll.
    const { scrollTop, clientHeight } = view.scrollDOM;
    if (!letter || put.head !== place.pos || place.y < 0 || place.y >= clientHeight * view.scaleY)
      return restore.release();
    // Only the bottom depends on rounded DOM heights. The top is exactly zero.
    const clipped =
      seen < place.y ? scrollTop === 0 : Math.abs(view.scrollDOM.scrollHeight - clientHeight - scrollTop) < 1;
    if (!clipped) return restore.keep(put, focus, seen - place.y);
  }
  restore.keep(put, focus);
}

/** One block as it is drawn: screen pixels below the top of the view, and the lines of source in it. */
interface Drawn {
  top: number;
  bottom: number;
  /** From the top of the block to the top of its first letter. */
  inset: number;
  first: number;
  lines: number;
}

function insetOf(element: HTMLElement, top: number): number {
  const { ownerDocument } = element;
  const texts = ownerDocument.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  while (texts.nextNode()) {
    const text = texts.currentNode as unknown as globalThis.Text;
    const begins = text.data.search(/\S/);
    if (begins < 0) continue;
    const range = ownerDocument.createRange();
    range.setStart(text, begins);
    range.setEnd(text, begins + 1);
    const letter = range.getClientRects()[0];
    return letter ? Math.max(0, letter.top - top) : 0;
  }
  return 0;
}

/** Reads the drawn blocks of a page, in the order of the page and by where they begin in the source. */
function reader(scroller: HTMLElement, blocks: readonly ReadBlock[], doc: Text) {
  const top = scroller.getBoundingClientRect().top;
  // In a raw table the marks do not grow in order.
  const starts = bySource(blocks);
  const span = (index: number) => {
    const { element } = blocks[index] as ReadBlock;
    const rect = element.getBoundingClientRect();
    const next = blocks[index + 1]?.element;
    // What a raw HTML block opens can hold the blocks after it: its own part ends where they begin.
    let bottom = rect.bottom;
    if (next && element.contains(next)) bottom = Math.min(bottom, next.getBoundingClientRect().top);
    else if (!next || element.nextElementSibling !== next) {
      // One raw mark can own several siblings. Stop before the sibling holding the next
      // mark (including a wrapped table), or at this parent's end when it is in another section.
      const head = element.parentElement?.hasAttribute("data-wide") ? element.parentElement : element;
      const parent = head.parentElement;
      let stop: HTMLElement | null = next ?? null;
      while (stop && stop.parentElement !== parent) stop = stop.parentElement;
      const tail = stop ? stop.previousElementSibling : parent?.lastElementChild;
      if (tail && tail !== head) bottom = Math.max(bottom, tail.getBoundingClientRect().bottom);
      // A raw block can open a sibling container and fill it before the next mark.
      // Reader sections and wide-table wrappers instead belong to the next block.
      if (
        next &&
        stop &&
        stop !== next &&
        !stop.hasAttribute("data-wide") &&
        !stop.hasAttribute("data-reading-section")
      ) {
        const boundary = next.getBoundingClientRect();
        if (boundary.height) bottom = Math.max(bottom, boundary.top);
      }
    }
    return { top: rect.top - top, bottom: Math.max(rect.top, bottom) - top };
  };
  const shown = (index: number) => (blocks[index]?.element.getBoundingClientRect().height ?? 0) > 0;
  return {
    shown,
    firstInView() {
      // A zero-height box says nothing about its neighbours.
      const endsAbove = (index: number) => {
        const rect = blocks[index]!.element.getBoundingClientRect();
        return rect.height > 0 && rect.bottom <= top;
      };
      let end = -1;
      for (let i = 0; i < blocks.length; i++) {
        if (!shown(i)) continue;
        if (span(i).bottom > 0) return i;
        if (!blocks[i]!.resting || i <= end) continue;
        // Only readWindow sets resting. Adjacent resting boxes are sibling flow roots.
        // Double the reach only while the whole interval is above the viewport.
        // Check one extra sibling so span() still handles the last mark of a run.
        end = i;
        for (let step = 2; ; step *= 2) {
          while (end <= i + step && blocks[end + 1]?.resting) {
            if (blocks[end]!.element.nextElementSibling !== blocks[end + 1]!.element) break;
            end++;
          }
          if (end <= i + 1 || !endsAbove(end - 1)) break;
          i = end - 1;
        }
        let high = end - 1;
        while (i + 1 < high) {
          const mid = (i + high) >>> 1;
          if (endsAbove(mid)) i = mid;
          else high = mid;
        }
      }
      return -1;
    },
    draw(index: number): Drawn {
      const { at, element } = blocks[index] as ReadBlock;
      const edges = span(index);
      const first = doc.lineAt(Math.min(at, doc.length)).number;
      const next = starts.next(at);
      let last = next === undefined ? doc.lines : doc.lineAt(Math.min(next, doc.length)).number - 1;
      while (last > first && !doc.line(last).text.trim()) last -= 1;
      return { ...edges, inset: insetOf(element, edges.top + top), first, lines: Math.max(1, last - first + 1) };
    },
  };
}

const lineTop = ({ top, bottom, inset, lines }: Drawn, line: number) => top + ((bottom - top) / lines) * line + inset;

/** Where the letter at `pos` is, by the block that begins last before it. Nothing above the first block. */
function topOf(scroller: HTMLElement, blocks: readonly ReadBlock[], doc: Text, pos: number): number | undefined {
  const page = reader(scroller, blocks, doc);
  const line = doc.lineAt(Math.min(pos, doc.length));
  const found = bySource(blocks).lastShown(line.to, page.shown);
  if (found < 0) return undefined;
  const drawn = page.draw(found);
  return lineTop(drawn, Math.min(line.number - drawn.first, drawn.lines));
}

/** The first marked block that ends in view, and of a long one the line at the top of the view.
 * A raw HTML block can extend past its last marked element. */
function readMarkedPlace(scroller: HTMLElement, blocks: readonly ReadBlock[], doc: Text): SeenPlace | undefined {
  const put = inPage.get(scroller);
  if (put && put.blocks === blocks) {
    const now = topOf(scroller, blocks, doc, put.place.pos) ?? -scroller.scrollTop;
    if (Math.abs(now - put.seen) <= SAME) return put.place;
  }
  const page = reader(scroller, blocks, doc);
  const index = page.firstInView();
  if (index < 0) return;
  const drawn = page.draw(index);
  const line = drawn.top < 0 ? Math.floor((-drawn.top * drawn.lines) / (drawn.bottom - drawn.top)) : 0;
  const at = Math.min((blocks[index] as ReadBlock).at, doc.length);
  return { pos: line ? doc.line(drawn.first + line).from : at, y: lineTop(drawn, line) };
}

/** A split preview can be scrolled beyond the first element of a final raw HTML block.
 * Keep its offset from that mark so the redraw measures the right section before scrolling. */
export function readPreviewPlace(
  scroller: HTMLElement,
  blocks: readonly ReadBlock[],
  doc: Text,
): SeenPlace | undefined {
  const place = readMarkedPlace(scroller, blocks, doc);
  if (place) return place;
  const last = blocks.findLast(({ element }) => element.getBoundingClientRect().height > 0);
  if (!last) return;
  const pos = Math.min(last.at, doc.length);
  const y = topOf(scroller, blocks, doc, pos);
  return y === undefined ? undefined : { pos, y };
}

/** The reading view needs a source position even when returning to the editor. */
export function readPlace(scroller: HTMLElement, blocks: readonly ReadBlock[], doc: Text): SeenPlace {
  return readPreviewPlace(scroller, blocks, doc) ?? { pos: 0, y: 0 };
}

/** Scrolls so that `place` is where it says. */
export function showPlace(scroller: HTMLElement, blocks: readonly ReadBlock[], doc: Text, place: SeenPlace): void {
  const { height } = scroller.getBoundingClientRect();
  if (!height) return;
  const now = topOf(scroller, blocks, doc, place.pos);
  if (now === undefined) scroller.scrollTop = 0;
  // Offsets are not zoomed, what is measured on the screen is.
  else scroller.scrollTop += ((now - place.y) * scroller.offsetHeight) / height;
  const seen = topOf(scroller, blocks, doc, place.pos) ?? -scroller.scrollTop;
  inPage.set(scroller, { place, blocks, seen });
}
