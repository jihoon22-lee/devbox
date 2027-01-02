// Selecting text over rows of which only those near the screen are drawn.
import { type KeyboardEvent, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useToasts } from "../../../ui";
import { rowOf, selectedText, shownText } from "./copy";
import type { Feed } from "./feed";
import { positionOf, rowAt } from "./rowPlace";

export interface SelectedRows {
  /** The rows the selection starts and ends in: they stay drawn. */
  readonly ends: { readonly current: readonly number[] };
  /** Text is being selected with the button of the mouse held down. */
  readonly dragging: { readonly current: boolean };
}

const between = (value: number, from: number, to: number) => Math.max(from, Math.min(value, to));

/**
 * While the list scrolls by itself the pointer is beside it, and the selection reaches into what stands
 * there. It is made to end where the list does: that is what the reader saw selected.
 */
function endInside(list: HTMLElement, { clientX, clientY }: PointerEvent) {
  const selection = getSelection();
  if (!selection || rowOf(list, selection.anchorNode) === undefined) return;
  if (rowOf(list, selection.focusNode) !== undefined) return;
  const { top, bottom } = list.getBoundingClientRect();
  // Without the scroll bar. A row without text has no box.
  const row = list.querySelector("[data-row]:not([hidden])")!.getBoundingClientRect();
  const y = between(clientY, top + 1, bottom - 1);
  // A button may lie over the list at its right.
  for (const x of [between(clientX, row.left + 1, row.right - 1), row.left + 1]) {
    const at = document.caretPositionFromPoint(x, y);
    if (!at || rowOf(list, at.offsetNode) === undefined) continue;
    selection.extend(at.offsetNode, at.offset);
    return;
  }
}

/** Which rows a selection holds on to. Nothing is drawn again for it. */
export function useSelectedRows(list: RefObject<HTMLElement | null>): SelectedRows {
  const ends = useRef<readonly number[]>([]);
  const pressed = useRef(false);
  const [selected] = useState(
    (): SelectedRows => ({
      ends,
      dragging: {
        get current() {
          return pressed.current && getSelection()?.isCollapsed === false;
        },
      },
    }),
  );
  useEffect(() => {
    const note = () => {
      const box = list.current;
      const selection = getSelection();
      // A press is where a selection may start: its row may be gone before the pointer moves.
      const rows = box && selection && (pressed.current || !selection.isCollapsed);
      ends.current = rows ? [selection.anchorNode, selection.focusNode].flatMap((node) => rowOf(box, node) ?? []) : [];
    };
    const press = ({ button, target }: PointerEvent) => {
      pressed.current = button === 0 && !!list.current?.contains(target as Node);
    };
    const release = (event: PointerEvent) => {
      if (!pressed.current) return;
      if (event.type === "pointerup" && list.current) endInside(list.current, event);
      pressed.current = false;
      note();
    };
    document.addEventListener("selectionchange", note);
    document.addEventListener("pointerdown", press, true);
    window.addEventListener("pointerup", release, true);
    window.addEventListener("pointercancel", release, true);
    return () => {
      document.removeEventListener("selectionchange", note);
      document.removeEventListener("pointerdown", press, true);
      window.removeEventListener("pointerup", release, true);
      window.removeEventListener("pointercancel", release, true);
    };
  }, [list]);
  // After every drawing. An end row that is not held any more: what is left would pass for all that was selected.
  useLayoutEffect(() => {
    if (ends.current.every((position) => rowAt(list.current!, position))) return;
    ends.current = [];
    getSelection()?.removeAllRanges();
  });
  return selected;
}

/** What a range takes from the list. A press three times on the text above it ends at its start, with nothing of it. */
function textInside(list: HTMLElement, range: Range): string {
  const inside = document.createRange();
  inside.selectNodeContents(list);
  if (!range.intersectsNode(list)) return "";
  if (range.compareBoundaryPoints(Range.START_TO_START, inside) > 0)
    inside.setStart(range.startContainer, range.startOffset);
  if (range.compareBoundaryPoints(Range.END_TO_END, inside) < 0) inside.setEnd(range.endContainer, range.endOffset);
  return inside.toString();
}

/** Make side-by-side text one line until the browser has finished reading it. */
function prepareCopy(box: HTMLElement) {
  box.dataset.copying = "";
  requestAnimationFrame(() => delete box.dataset.copying);
}

function copiedText(
  box: HTMLElement,
  selection: Selection,
  feed: Feed,
  opened: ReadonlyMap<string, unknown>,
  folded?: ReadonlyMap<number, string>,
) {
  const stored = (position: number) => {
    const item = feed.row(position);
    return item && (folded?.get(position) ?? shownText(item, opened, feed.row(position - 1)?.body));
  };
  const range = selection.getRangeAt(0);
  const row = range.startContainer;
  if (
    row instanceof Element &&
    row.hasAttribute("data-row-text") &&
    row === range.endContainer &&
    range.startOffset === 0 &&
    range.endOffset === row.childNodes.length &&
    row.querySelector("[data-reading], [data-pending-part]")
  ) {
    const position = rowOf(box, row);
    const text = position === undefined ? undefined : stored(position);
    if (text === undefined) throw new Error("The selected row is not held");
    return text;
  }
  return selectedText(box, selection, stored);
}

/**
 * Copies a selection over several rows. The browser would copy only what is drawn. It tells of a copy
 * where the selection starts, which may be above the list, so the whole document is listened to.
 */
export function useCopiedRows(
  list: RefObject<HTMLElement | null>,
  feed: Feed,
  opened: ReadonlyMap<string, unknown>,
  folded?: ReadonlyMap<number, string>,
): () => string {
  useEffect(() => {
    /** Whether every row of a selection that goes beyond the list, at one side of it or at both, is drawn. */
    const allDrawn = (box: HTMLElement, first: number | undefined, last: number | undefined) => {
      const { older, newer } = feed.edges();
      if ((first === undefined && older) || (last === undefined && newer)) return false;
      const rows = feed.positions().filter((each) => each >= (first ?? each) && each <= (last ?? each));
      return rows.every((each) => folded?.get(each) === "" || rowAt(box, each));
    };
    const copy = (event: ClipboardEvent) => {
      const box = list.current;
      const selection = getSelection();
      // Answered: by an editor, or by another list that the selection also reaches.
      if (event.defaultPrevented) return;
      if (!box || !selection || selection.isCollapsed || !event.clipboardData) return;
      const range = selection.getRangeAt(0);
      if (!textInside(box, range)) return;
      const first = rowOf(box, range.startContainer);
      const last = rowOf(box, range.endContainer);
      prepareCopy(box);
      try {
        if ((first === undefined || last === undefined) && allDrawn(box, first, last)) return;
        const text = copiedText(box, selection, feed, opened, folded);
        if (text === undefined && first !== undefined && first === last) return;
        event.preventDefault();
        if (text === undefined) throw new Error("Rows between the ends are not drawn");
        event.clipboardData.setData("text/plain", text);
      } catch {
        event.preventDefault();
        // A part of it must not pass for all of it. The clipboard and the selection stay as they were.
        useToasts.getState().push({ tone: "warn", title: "클립보드에 복사하지 못했습니다" });
      }
    };
    document.addEventListener("copy", copy);
    return () => document.removeEventListener("copy", copy);
  }, [list, feed, opened, folded]);

  // The menu needs the same text now, before focus moves. Both ends must belong to this conversation.
  return () => {
    const box = list.current;
    const selection = getSelection();
    if (!box || !selection || selection.isCollapsed) return "";
    if (rowOf(box, selection.anchorNode) === undefined || rowOf(box, selection.focusNode) === undefined) return "";
    prepareCopy(box);
    try {
      return copiedText(box, selection, feed, opened, folded) ?? selection.toString();
    } catch {
      useToasts.getState().push({ tone: "warn", title: "고른 대화 내용을 모두 읽지 못했습니다" });
      return "";
    }
  };
}

/** What Ctrl+A selects by itself: a field that is written in. */
const WRITTEN = "textarea, [contenteditable], input:not([type='radio'], [type='checkbox'])";

/**
 * Ctrl+A in the list selects the text of one row: the one with the focus or the selection, else the
 * `first` on screen. True: it was that key.
 */
export function selectsRow(event: KeyboardEvent, list: HTMLElement, first: () => number | undefined): boolean {
  const { code, ctrlKey, altKey, metaKey, shiftKey } = event;
  const target = event.target as Element;
  if (code !== "KeyA" || !ctrlKey || altKey || metaKey || shiftKey || target.closest(WRITTEN)) return false;
  event.preventDefault();
  const position = positionOf(target) ?? rowOf(list, getSelection()?.focusNode ?? null) ?? first();
  const text = position === undefined ? null : rowAt(list, position)?.querySelector("[data-row-text]");
  if (text) getSelection()?.selectAllChildren(text);
  return true;
}

/**
 * Whether a click is the end of a drag over text that can also be pressed. Keys click without a drag, and
 * other text may be selected meanwhile. Behind the last letter of a row the selection ends in the next one.
 */
export function endsDrag({ detail, target }: { detail: number; target: EventTarget }): boolean {
  const pressed = (target as Element).closest("[data-selectable]");
  const selection = getSelection();
  if (!pressed || !detail || !selection || selection.isCollapsed) return false;
  return pressed.contains(selection.anchorNode) || pressed.contains(selection.focusNode);
}
