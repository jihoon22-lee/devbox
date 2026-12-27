import { type Ref, useEffect, useImperativeHandle, useLayoutEffect, useRef } from "react";
import { Button, useToasts } from "../../ui";
import { usePane } from "../../workbench/pane";
import type { Target } from "../../workbench/target";
import type { DatabaseSlot } from "./database/slot";
import s from "./preview.module.css";
import { RenderedPreview } from "./RenderedPreview";
import { pickedBlocks, type ReadBlock } from "./readMarks";
import { useNoteLinks } from "./useNoteLinks";
import type { Rendering } from "./useRendering";
import { type KeptPlace, linesOf, movedPos, placeNow, readPlace, type SeenPlace, showPlace } from "./viewPlace";

/** What the rest of the note's screen asks of the reading view. */
export interface Reader {
  /** Puts the line at `at` of `text` near the top. False when it is not known where that is. */
  show(at: number, text: string): boolean;
  showFound(at: number | undefined): void;
  /** Writes down where the reader is. */
  keep(): void;
  focus(): void;
  /** The source of the blocks in which something is selected; empty when nothing is. */
  picked(): string;
}

/**
 * A note to read: what the daemon made of it. It has no cursor, so its body takes the focus itself and
 * scrolls with the keys. A new drawing stays at the line that was read.
 */
export function ReadView({
  ref,
  path,
  database,
  rendering,
  kept,
  staying,
  onOpen,
  onOpenTarget,
}: {
  ref: Ref<Reader>;
  path: string;
  database?: DatabaseSlot;
  rendering: Rendering;
  /** Where to begin; and where the reader was, once this view or its drawing goes. */
  kept: { current: KeptPlace | undefined };
  /** False when another view was chosen and only this one is still to go. */
  staying: boolean;
  onOpen(path: string, show?: "behind"): void;
  onOpenTarget?(target: Target, show?: "behind"): void;
}) {
  const { drawing, error, again, locked, onTask } = rendering;
  const scroller = useRef<HTMLElement>(null);
  const blocks = useRef<readonly ReadBlock[]>([]);
  const prepare = useRef<((at: number) => void) | undefined>(undefined);
  const cached = useRef<{ text: string; lines: ReturnType<typeof linesOf> } | undefined>(undefined);
  const lines = (text: string) => {
    if (cached.current?.text !== text) cached.current = { text, lines: linesOf(text, drawing?.docId) };
    return cached.current.lines;
  };
  // The place that is held while pictures and diagrams come in late, until the user moves.
  const held = useRef<SeenPlace>(undefined);
  const { follow, choice } = useNoteLinks(path, onOpen, onOpenTarget);

  const go = (place: SeenPlace) => {
    if (!scroller.current || !drawing) return;
    held.current = place;
    prepare.current?.(place.pos);
    showPlace(scroller.current, blocks.current, lines(drawing.text), place);
  };
  const keep = () => {
    if (!scroller.current || !drawing || !blocks.current.length) return;
    const { docId, text } = drawing;
    // A held place is not measured: a diagram may have pushed the page down a moment ago.
    const place = held.current ?? readPlace(scroller.current, blocks.current, lines(text));
    kept.current = { docId, text, place };
  };
  const latest = useRef({ go, keep });
  useLayoutEffect(() => {
    latest.current = { go, keep };
  });
  useImperativeHandle(ref, () => ({
    showFound(at) {
      if (!drawing || !scroller.current) return;
      if (at !== undefined) go({ pos: at, y: scroller.current.getBoundingClientRect().height / 3 });
      else {
        held.current = undefined;
        scroller.current.scrollTop = 0;
        useToasts.getState().push({ tone: "warn", title: "검색한 뒤 노트가 바뀌어 처음부터 보입니다." });
      }
    },
    show(at, text) {
      if (!drawing || !blocks.current.length) return false;
      go({ pos: movedPos(at, text, drawing.text), y: 8 });
      return true;
    },
    keep,
    focus: () => scroller.current?.focus({ preventScroll: true }),
    picked: () =>
      scroller.current && drawing ? pickedBlocks(scroller.current, blocks.current, lines(drawing.text)) : "",
  }));

  // Before the next drawing takes the place of this one, and before the view leaves the page.
  useLayoutEffect(() => {
    if (!drawing) return;
    const { keep } = latest.current;
    return keep;
  }, [drawing]);
  const drawn = (now: ReadBlock[], reveal?: (at: number) => void) => {
    prepare.current = reveal;
    blocks.current = now;
    held.current = undefined;
    const place = drawing && now.length ? placeNow(kept.current, drawing.docId, drawing.text) : undefined;
    if (place) go(place);
  };

  useEffect(() => {
    const node = scroller.current;
    if (!node || typeof ResizeObserver === "undefined") return;
    const sizes = new ResizeObserver(() => held.current && latest.current.go(held.current));
    sizes.observe(node);
    for (const child of node.children) sizes.observe(child);
    const moved = () => {
      held.current = undefined;
    };
    const events = ["wheel", "pointerdown", "keydown"] as const;
    for (const type of events) node.addEventListener(type, moved, { passive: true });
    return () => {
      sizes.disconnect();
      for (const type of events) node.removeEventListener(type, moved);
    };
  }, []);

  const { focusRequest, holdsFocus } = usePane();
  useEffect(() => {
    if (staying && focusRequest !== undefined && holdsFocus()) scroller.current?.focus({ preventScroll: true });
  }, [staying, focusRequest, holdsFocus]);

  return (
    <div className={s.read}>
      {error && (
        <div role="alert" className={s.readError}>
          {error}
          <Button size="sm" onClick={again}>
            다시 시도
          </Button>
        </div>
      )}
      <RenderedPreview
        database={database}
        label="읽기"
        tabIndex={0}
        callouts
        result={drawing?.rendered}
        checked={drawing?.checked}
        locked={locked}
        onNoteLink={follow}
        onTask={onTask}
        onDrawn={drawn}
        scrollRef={scroller}
      />
      {choice}
    </div>
  );
}
