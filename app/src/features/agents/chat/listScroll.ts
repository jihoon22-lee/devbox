import { defaultRangeExtractor, observeElementOffset, type Range, type Virtualizer } from "@tanstack/react-virtual";
import type { KeyboardEvent, MouseEvent, WheelEvent } from "react";
import { flushSync } from "react-dom";
import type { TimelineItem } from "../../../rpc/gen/rpc";
import { type Left, textLength } from "./EndButton";
import type { Feed } from "./feed";
import { atEnd, endTop, follows, type Scroll } from "./follow";
import type { JumpTo, ListHandle } from "./listHandle";
import type { Place } from "./places";
import { ReadingLine } from "./readingLine";
import { answersIn, childrenOf, insideOf, placeInChunk, positionOf, rowAt, topIn } from "./rowPlace";
import { sourcePending } from "./sourcePlace";
import { tailPlace } from "./toolGroups";
import type { SelectedRows } from "./useSelectedRows";

type Virtual = Virtualizer<HTMLDivElement, HTMLDivElement>;

/** This near to the first or last held row more are read. */
const NEAR = 10;
/** The list is hidden, and a row gone to is waited for, at most this long. */
const SETTLE_MS = 300;
/** A row whose long text is still being read has no chunks yet: it is waited for at most this long. */
const TEXT_MS = 5000;
/** A place that stayed the same for so many frames is the real one. */
const SAME = 2;
/** So much of a row is its head. */
const HEAD = 32;

const FIELDS = "input, textarea, select, [contenteditable]";
/** What changes the height of a row when it is pressed. */
const OPENS = "button[aria-expanded], [data-more]";

const scrollOf = (el: HTMLElement): Scroll => ({
  top: el.scrollTop,
  height: el.scrollHeight,
  view: el.clientHeight,
});

/** A request that wants an answer, or whose answer is on its way. */
const waits = (item: TimelineItem | undefined) =>
  item?.body.kind === "request" && (item.body.state.type === "open" || item.body.state.type === "answering");

/** A row whose text is parsed on from where it was: it would start over in a new component. */
const grows = (item: TimelineItem | undefined) =>
  !!item?.open && (item.body.kind === "answer" || item.body.kind === "thinking" || item.body.kind === "plan");

/** Where the list is being taken. Heights are found out on the way, so it is aimed at again until it stands still. */
interface Aim extends Pick<Place, "position" | "chunk" | "source" | "offset"> {
  hidden: boolean;
  since: number;
  /** The last `scrollTop` aimed at, and for how many frames it has been the same. */
  top?: number;
  same: number;
  /** Of a jump to a box: what had the focus when it was asked for. */
  from?: Element | null;
  /** The request that actually took the focus of this jump. */
  request?: Element;
  /** Of a jump to the answers of a request. */
  answers?: boolean;
  /** Of a jump. */
  landed?(): void;
  /** Of the way back to where the reader was. */
  back?: Place;
  /** Pieces of text near the screen that are laid out before they were ever painted. */
  near?: HTMLElement[];
}

/** How the list scrolls. The component draws what is said here, and tells every event and every drawing. */
export class ListScroll implements ListHandle {
  following: boolean;
  /** An open card holds the list, or is in use: nothing may move it on to the end. */
  holding = false;
  /** What was last when the reader left the end. */
  left: Left = { last: 0 };
  /** The first held row when older ones were asked for. */
  asked?: number;
  displayed?: readonly number[];
  manual = false;
  get destination() {
    return this.aim?.back ? undefined : this.aim?.position;
  }
  get readingAt() {
    const back = this.wanted === "end" ? undefined : this.wanted;
    return back?.position ?? this.aim?.back?.position ?? (this.following ? undefined : this.line?.position);
  }
  private box?: HTMLElement;
  private virtual?: Virtual;
  private report?: (top: number) => void;
  /** As it was after the last event or drawing. */
  private seen: Scroll = { top: 0, height: 0, view: 0 };
  private line?: ReadingLine;
  /** Rows have other heights than they were drawn with. */
  private late = false;
  /** A place to go to that has not been read yet. */
  private wanted?: Place | "end";
  /** The read of it that is out. */
  private out?: object;
  /** The last read of it failed, and the error still stands. */
  private failed = false;
  private aim?: Aim;
  private frame = 0;
  /** The held window can change during a jump. Do not give it up or report a new place meanwhile. */
  private reading = false;
  /** Counts the jumps and the ways to the end: only the last one goes on once it was read. */
  private turn = 0;
  /** Counts what the reader did. */
  private acts = 0;
  /** Open cards that `toEnd` went past. */
  private passed: ReadonlySet<number> = new Set();
  private pointed?: number;
  private focused?: number;
  /** The row with the focus: unlike `focused` it stays when the reader goes to the end. */
  private focusRow?: number;
  /** Open questions with a secret that was typed: it is written down nowhere else. */
  private secrets: number[] = [];

  constructor(
    public feed: Feed,
    place: Place | undefined,
    /** The `left` of the list that this window drew before. */
    left: Left | undefined,
    /** Draws the list. In an effect it is drawn before the browser paints. */
    private readonly redraw: () => void,
    private readonly connected: () => boolean,
    private readonly selected: SelectedRows,
  ) {
    this.following = !place;
    if (place) this.left = left?.last === place.last ? left : { last: place.last };
    this.wanted = place ?? (feed.edges().newer ? "end" : undefined);
  }

  get hidden(): boolean {
    return !!this.wanted || !!this.aim?.hidden;
  }

  /** Hears of the scrolling for the virtualizer, and lets this list tell it of its own moves at once. */
  observe: typeof observeElementOffset<HTMLDivElement> = (instance, tell) => {
    this.report = (top) => tell(top, false);
    return observeElementOffset(instance, tell);
  };

  /** Go along with height changes above the reading line. `step` handles its own row. */
  adjusts: NonNullable<Virtual["shouldAdjustScrollPositionOnItemSizeChange"]> = (item, _delta, virtual) => {
    const line = this.line?.position;
    const top = virtual.scrollOffset ?? 0;
    if (item.start < top + this.seen.view) this.drawSoon();
    return line === undefined ? item.start < top : (item.key as number) < line;
  };

  /** The library draws a row that grew on screen only after the browser painted it over the next one. */
  private drawSoon() {
    if (this.late) return;
    this.late = true;
    // After all rows were measured.
    queueMicrotask(() => {
      if (this.late) this.draw();
    });
  }

  /** Which rows are drawn: those near the screen, and those that would lose something. */
  drawn = (positions: readonly number[], open: readonly number[]) => (range: Range) => {
    const kept = open.filter((position) => {
      const item = this.feed.row(position);
      return grows(item) || (waits(item) && this.secrets.includes(position));
    });
    if (this.focusRow !== undefined) kept.push(this.focusRow);
    kept.push(...this.selected.ends.current);
    const indexes = kept.map((position) => positions.indexOf(position)).filter((index) => index >= 0);
    return [...new Set([...defaultRangeExtractor(range), ...indexes])].sort((a, b) => a - b);
  };

  /** `known`: the rows are as high as when the place was kept. */
  begin(box: HTMLElement, virtual: Virtual, known: boolean) {
    this.box = box;
    this.virtual = virtual;
    this.line = new ReadingLine(box, virtual, (position) => this.at(position));
    this.goBack(!known);
  }

  close() {
    this.turn++;
    this.late = false;
    // The list of a development build is closed and begun again at once.
    this.wanted ??= this.aim?.back;
    this.land();
    cancelAnimationFrame(this.frame);
  }

  /** Goes to the wanted place if its row is held. */
  private goBack(hidden: boolean) {
    const place = this.wanted;
    if (!place || place === "end" || !this.feed.row(place.position)) return false;
    this.wanted = undefined;
    this.aimAt({
      position: place.position,
      chunk: place.chunk,
      source: place.source,
      offset: place.offset,
      hidden,
      back: place,
    });
    return true;
  }

  /** Retry on return, reconnect or an error clearing. Wait while a failed read's error still stands.
   * An earlier error may be unrelated: the conversation can load when its state cannot. */
  read = () => {
    const { feed, wanted } = this;
    if (!feed.status().error) this.failed = false;
    if (!wanted || this.out || this.failed) return;
    const out = {};
    this.out = out;
    const reading = wanted === "end" ? feed.toEnd() : feed.show(wanted.position);
    void reading.then(() => {
      if (this.out !== out) return;
      this.out = undefined;
      if (this.wanted !== wanted) return;
      if (this.goBack(true)) return this.draw();
      this.failed = !!feed.status().error;
      // Not read: it is asked for again. Read, and there is no such row: the store is an earlier one.
      if (this.connected() && !this.failed) this.toEnd();
    });
  };

  /** The read that is out brings nothing any more: the next one is a first one. */
  forget = () => {
    this.out = undefined;
    this.failed = false;
  };

  /** After every drawing of the list. */
  step = () => {
    const { box, virtual, line, feed } = this;
    this.late = false;
    if (!box || !virtual || !line || this.wanted) return;
    // Rows are measured while they are put in: brings the places of all others up to date.
    virtual.getTotalSize();
    let changed = feed.edges().newer && this.follow(false);
    const formatted = !this.following && !this.aim && line.formatted();
    if (formatted) this.aimAt({ ...formatted, hidden: false });
    if (this.aim) this.takeAim();
    const card = this.following ? this.card() : undefined;
    const used = this.following && (this.inUse() || this.selected.dragging.current);
    if (this.following && !this.aim && !used) this.move(endTop(scrollOf(box), card));
    // Otherwise the reader scrolled, and the event is still to come: it goes by what was before.
    if (this.following || Math.abs((virtual.scrollOffset ?? 0) - box.scrollTop) < 1) {
      const moved = this.following || this.aim ? undefined : line.moved();
      if (moved === undefined) line.take();
      else {
        // The browser or the library may have seen to it already.
        this.move(box.scrollTop + moved);
        line.putBack();
      }
      this.seen = scrollOf(box);
    }
    const holding = !!card || used;
    changed = holding !== this.holding || changed;
    this.holding = holding;
    if (this.tell() || changed) this.redraw();
  };

  /** The box got another height. */
  resized = () => {
    if (this.box) this.draw();
  };

  scrolled = () => {
    if (!this.box) return;
    const before = this.seen;
    this.seen = scrollOf(this.box);
    this.line?.scrolled();
    if (this.hidden || this.aim) return;
    const next = follows(this.following, before, this.seen) && !this.feed.edges().newer;
    if (this.follow(next) || this.tell()) this.draw();
  };

  wheel = (event: WheelEvent) => {
    if (event.ctrlKey) return;
    if (event.deltaY < 0 && this.box && this.box.scrollTop > 0) this.stop();
    else this.takeOver();
  };

  /** The reader scrolls: nothing else takes the list anywhere. */
  takeOver = () => {
    this.acts++;
    if (!this.aim) return;
    this.land();
    this.draw();
  };

  key = (event: KeyboardEvent) => {
    const { key, target } = event;
    const plain = !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    if ((target as Element).closest(FIELDS)) return;
    // Tab can enter the request before the frames that finish the jump.
    if (plain && key === "Tab" && this.aim?.request === target) {
      this.acts++;
      return this.finish();
    }
    if (!plain || (key !== "Home" && key !== "End")) return this.takeOver();
    event.preventDefault();
    if (key === "End") this.toEnd();
    else void this.jump(1, "row");
  };

  /** Before the press does anything: the button that is pressed stays where it is. */
  pressed = (event: MouseEvent) => {
    if (!(event.target as Element).closest(OPENS)) return;
    this.stop();
    this.line?.take();
    const { acts } = this;
    // The new height is there once it was laid out.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (acts === this.acts && this.stands() && this.follow(true)) this.draw();
      }),
    );
  };

  typed = () => {
    const fields = this.box?.querySelectorAll<HTMLInputElement>("input[type=password]") ?? [];
    this.secrets = [...fields].flatMap((field) => (field.value ? (positionOf(field) ?? []) : []));
  };

  /** Which row the pointer is on, and which one has the focus. */
  use(kind: "focused" | "pointed", position: number | undefined) {
    const before = this.inUse();
    if (kind === "focused") this.focusRow = position;
    this[kind] = position;
    if (before !== this.inUse()) this.redraw();
  }

  /** Where the reader is. `undefined`: at the end. `null`: it is not known now. */
  place = (): Place | undefined | null => {
    if (!this.box || this.hidden || this.reading) return null;
    if (this.aim) {
      // Hiding a tab between the first formatting and the final measurement must keep the raw line.
      const { position, offset, source, back } = this.aim;
      return source === undefined || back ? null : { position, offset, source, last: this.left.last, atMs: Date.now() };
    }
    if (this.following) return this.feed.positions().length ? undefined : null;
    const line = this.line?.now();
    if (!line) return null;
    const { position, offset, chunk, source } = line;
    const at = chunk ? { position, ...placeInChunk(chunk, offset) } : { position, offset, source };
    // Not the last row of now: what came since the reader left the end is still to be read.
    return { ...at, last: this.left.last, atMs: Date.now() };
  };

  toEnd = () => {
    const turn = ++this.turn;
    this.acts++;
    // What was asked for before may still bring another window.
    const held = !this.reading && !this.wanted && !this.feed.status().loading && !this.feed.edges().newer;
    this.wanted = undefined;
    this.land();
    const go = () => {
      this.passed = new Set(this.feed.open());
      // The reader wants to leave the card: it is in use again when the pointer or the focus comes back.
      this.pointed = undefined;
      this.focused = undefined;
      this.follow(true);
      this.draw();
    };
    if (held) return go();
    this.reading = true;
    void this.feed.toEnd().then(() => {
      if (turn !== this.turn) return;
      this.reading = false;
      if (!this.feed.edges().newer) go();
    });
  };

  sees = (position: number) => {
    const item = this.at(position);
    if (!item || !this.box || this.hidden) return "none";
    const { scrollTop, clientHeight } = this.box;
    const bottom = scrollTop + clientHeight;
    if (item.start < scrollTop - 1 || item.start + HEAD > bottom) return "none";
    return item.end > bottom + 1 ? "head" : "all";
  };

  jump = async (position: number, to: JumpTo) => {
    const turn = ++this.turn;
    const from = to === "row" ? undefined : document.activeElement;
    const { following } = this;
    this.acts++;
    this.wanted = undefined;
    this.land();
    this.reading = true;
    // Lets go of the end: the rows that are read are not trimmed away again.
    this.follow(false);
    this.draw();
    const found = await this.feed.show(position);
    if (turn !== this.turn) return found;
    this.reading = false;
    if (!found) {
      if (following) this.follow(!this.feed.edges().newer);
      this.draw();
      return false;
    }
    await new Promise<void>((landed) => {
      this.aimAt({ position, offset: 0, hidden: false, from, answers: to === "answers", landed });
      this.draw();
    });
    return true;
  };

  private draw() {
    flushSync(this.redraw);
  }

  private follow(next: boolean): boolean {
    if (next === this.following) return false;
    this.following = next;
    if (!next) {
      const last = this.feed.last();
      this.left = { last, length: textLength(this.feed.row(last)) };
    }
    return true;
  }

  private stop() {
    this.acts++;
    this.land();
    this.follow(false);
    this.draw();
  }

  /** The list stands at the end of the conversation. */
  private stands() {
    return !!this.box && atEnd(scrollOf(this.box)) && !this.feed.edges().newer;
  }

  private at(position: number) {
    return this.virtual?.measurementsCache[(this.displayed ?? this.feed.positions()).indexOf(position)];
  }

  /** The oldest open card that was not read past. */
  private card() {
    const { scrollTop } = this.box!;
    for (const position of this.feed.open()) {
      if (this.passed.has(position) || !waits(this.feed.row(position))) continue;
      const item = this.at(position);
      if (item && item.end > scrollTop) return { top: item.start, bottom: item.end };
    }
    return undefined;
  }

  /** The pointer or the focus is in an open card on screen: a button would move away under the hand. */
  private inUse() {
    return [this.pointed, this.focused].some((position) => {
      if (!this.box || position === undefined || !waits(this.feed.row(position))) return false;
      const { scrollTop, clientHeight } = this.box;
      const item = this.at(position);
      return !!item && item.end > scrollTop && item.start < scrollTop + clientHeight;
    });
  }

  private move(top: number) {
    const box = this.box!;
    const before = box.scrollTop;
    // Less than a pixel counts: on a scaled display it would add up with every way back.
    if (Math.abs(before - top) < 0.5) return;
    // There the end is a fraction behind the whole number: the browser stops at it.
    box.scrollTop = top >= box.scrollHeight - box.clientHeight ? top + 1 : top;
    if (box.scrollTop !== before) this.report?.(box.scrollTop);
  }

  private aimAt(aim: Omit<Aim, "since" | "same">) {
    this.aim = { ...aim, since: performance.now(), same: 0 };
    this.feed.place(aim.position);
    this.watch();
  }

  /** Puts the list where it is to go. False: the row, or its text, is not drawn yet. */
  private takeAim(): boolean {
    const aim = this.aim!;
    const item = this.at(aim.position);
    const row = rowAt(this.box!, aim.position);
    const inside = row ? insideOf(row, aim) : undefined;
    if (!item) return false;
    // The top of the row until it is drawn: its height is a guess, and a list far below it never draws it.
    aim.top = row && aim.answers ? this.toAnswers(row, item) : item.start + (inside ?? 0);
    this.move(aim.top);
    if (!row || inside === undefined) return false;
    // A source can change into a long row one drawing before the virtualizer extends the list.
    // Measuring the first screen then would settle on the estimated height of the actual target.
    if (
      aim.source !== undefined &&
      this.box!.scrollTop + 1 < aim.top &&
      item.start + row.offsetHeight > this.box!.scrollHeight + 1
    )
      return false;
    if (!aim.near) {
      aim.near = this.layOut();
      return this.takeAim();
    }
    if (aim.from !== undefined) {
      const { activeElement } = document;
      // The button that asked may be gone.
      if (activeElement === aim.from || activeElement === document.body) {
        ((aim.answers && answersIn(row)) || row).focus({ preventScroll: true });
        if (document.activeElement === row && waits(this.feed.row(aim.position))) aim.request = row;
        // A low pane may have scrolled the list itself away.
        this.box!.scrollIntoView?.({ block: "nearest" });
      }
      aim.from = undefined;
    }
    return aim.source === undefined || !sourcePending(row, aim.source);
  }

  /** The shortest way to the answers of a card. The head of one that is higher than the list goes out of view. */
  private toAnswers(row: HTMLElement, { start, end }: { start: number; end: number }) {
    const { scrollTop, clientHeight } = this.box!;
    const answers = answersIn(row);
    const last = end - start > clientHeight && answers ? start + topIn(answers) : start;
    return Math.min(Math.max(scrollTop, end - clientHeight), last);
  }

  /**
   * The browser guesses the height of a piece until it painted it once, a frame too late for a list that
   * is shown at once, and too small for an offset. Those near the screen are given their real one now.
   */
  private layOut(): HTMLElement[] {
    const box = this.box!;
    const { top, bottom, height } = box.getBoundingClientRect();
    const near = (boxes: HTMLElement[]) => {
      const found = boxes.filter((each) => {
        const at = each.getBoundingClientRect();
        return at.bottom > top - height && at.top < bottom + height;
      });
      // `auto` contains them as well: without it their margins would collapse.
      for (const { style } of found) Object.assign(style, { contentVisibility: "visible", contain: "content" });
      return found;
    };
    const parts = near([...box.querySelectorAll<HTMLElement>("[data-part]")]);
    return [...parts, ...near(parts.flatMap(childrenOf))];
  }

  private watch() {
    const { aim } = this;
    cancelAnimationFrame(this.frame);
    this.frame = requestAnimationFrame(() => {
      if (!aim || this.aim !== aim) return;
      const before = aim.top;
      const drawn = this.takeAim();
      aim.same = drawn && Math.abs((aim.top ?? 0) - (before ?? 0)) < 1 ? aim.same + 1 : 0;
      const waited = performance.now() - aim.since;
      const waitsForText = aim.chunk !== undefined || aim.source !== undefined;
      if (aim.same < SAME && waited < (waitsForText ? TEXT_MS : SETTLE_MS)) {
        if (aim.hidden && waited >= SETTLE_MS) {
          aim.hidden = false;
          this.draw();
        }
        return this.watch();
      }
      this.finish();
    });
  }

  private finish() {
    const jumped = this.aim?.landed;
    this.land();
    // A row that was gone to and stands at the end is followed from there.
    if (jumped && this.stands()) this.follow(true);
    this.draw();
  }

  private land() {
    const { aim } = this;
    this.aim = undefined;
    for (const { style } of aim?.near ?? []) Object.assign(style, { contentVisibility: "", contain: "" });
    aim?.landed?.();
  }

  /** Tells the feed where the reader is, and reads on near an edge. True: older rows were asked for. */
  private tell(): boolean {
    const { feed, seen } = this;
    const held = feed.positions();
    const positions = this.displayed ?? held;
    const item = this.aim || this.reading ? undefined : this.virtual?.getVirtualItemForOffset(seen.top);
    if (!item || !positions.length) return false;
    // At the end fewer rows are held: not all of a long selection.
    const selects = this.selected.ends.current.length > 0;
    const tail = this.following && atEnd(seen) && !selects;
    feed.place(tail ? tailPlace(held, positions, item.index, NEAR) : (item.key as number));
    if (feed.status().error || this.manual) return false;
    const { older, newer } = feed.edges();
    const last = this.virtual!.getVirtualItemForOffset(seen.top + seen.view)!;
    if (newer && last.index >= positions.length - NEAR) feed.loadNewer();
    if (!older || item.index >= NEAR) return false;
    feed.loadOlder();
    const asked = this.asked !== positions[0];
    this.asked = positions[0];
    return asked;
  }
}
