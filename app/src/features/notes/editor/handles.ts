/**
 * On the left of the block under the pointer: a handle, which opens the block's menu when it is pressed and moves the
 * block when it is dragged, and a [+], which puts a new block under it. On a free blank line there is only the [+].
 */
import type { EditorState, Extension } from "@codemirror/state";
import { BlockType, type EditorView, type PluginValue, type ViewUpdate } from "@codemirror/view";
import { closeSyllable, composing, quiet, whenQuiet } from "../../documents/composition";
import { moveTo } from "../blocks/move";
import type { Planned } from "../blocks/plan";
import { blockItems, refused, runBlock, type SeenBlock, seenNow } from "../blocks/run";
import { siblings, type Unit, unitAt } from "../blocks/unit";
import { hiddenFolds } from "./blocks";
import { textStart } from "./caret";
import { later, noteHost, on, plugin } from "./guard";
import { openInsertAt, spotAt } from "./slash";

/** The handle is 44 px wide and lies in the 48 px left of the text. Right of the text are 24 px. */
const LEFT = 2;
const HEIGHT = 24;
const BESIDE = 48 + 24;
/** A press that moves no further is not a drag. */
const SLACK = 5;
/** So near to the upper or lower end a drag scrolls. */
const EDGE = 32;

/** Which of `count` heights, in order from the top, is nearest to `y`. */
export function nearest(count: number, heightOf: (index: number) => number, y: number): number {
  let low = 0;
  let high = count - 1;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (y <= (heightOf(middle) + heightOf(middle + 1)) / 2) high = middle;
    else low = middle + 1;
  }
  return low;
}

/** The boundaries of `among` that are seen. Of those in hidden text only the last one is, below the folded line. */
export function seams(state: EditorState, among: readonly Unit[]): number[] {
  const hidden = hiddenFolds(state);
  const visible: number[] = [];
  let next = 0;
  for (const [index, unit] of among.entries()) {
    while (next < hidden.length && hidden[next]!.to < unit.from) next++;
    if (next === hidden.length || unit.from <= hidden[next]!.from) visible.push(index);
  }
  visible.push(among.length);
  return visible;
}

const SVG = "http://www.w3.org/2000/svg";
/** Two columns of three dots, and a plus. */
const DOTS = "M9 5h.01M9 12h.01M9 19h.01M15 5h.01M15 12h.01M15 19h.01";
const PLUS = "M12 5v14M5 12h14";
function drawn(lines: string, width: number): SVGElement {
  const svg = document.createElementNS(SVG, "svg");
  const path = document.createElementNS(SVG, "path");
  svg.setAttribute("viewBox", "0 0 24 24");
  path.setAttribute("d", lines);
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", String(width));
  path.setAttribute("stroke-linecap", "round");
  svg.append(path);
  return svg;
}

/** The block at `pos` that has a handle, as far as the note is parsed by now. */
function blockAt(state: EditorState, pos: number): Unit | null {
  const unit = state.readOnly ? null : unitAt(state, pos, 0);
  return unit && unit !== "unread" && unit.kind !== "front" ? unit : null;
}
/** The block that a new one is put under at `pos`, or the free blank line there. */
function besideAt(state: EditorState, pos: number): { unit: Unit | null; from: number } | null {
  const spot = state.readOnly ? "unread" : spotAt(state, pos, 0);
  if (typeof spot === "string") return null;
  if (spot.at !== "below") return { unit: null, from: spot.from };
  return spot.unit.kind === "front" ? null : { unit: spot.unit, from: spot.unit.from };
}

interface Press {
  pointer: number;
  /** Where it began. */
  x: number;
  y: number;
  /** The height of the pointer now. */
  now: number;
  unit: Unit;
  seen: SeenBlock;
  /** It has gone further than a press does. */
  drags: boolean;
  /** What the block can go in front of. Not while a syllable is open: the text may change when it closes. */
  among: Unit[] | null;
  seams: readonly number[];
  /** What a release does at each boundary that the pointer came to: the first is above all of `among`. */
  plans: Map<number, Planned>;
  at: number;
  scrolls: boolean;
  ends: (() => void)[];
}

class Handle implements PluginValue {
  private readonly dom = document.createElement("div");
  private readonly plus = document.createElement("button");
  private readonly grip = document.createElement("button");
  private readonly line = document.createElement("div");
  private unit: Unit | null = null;
  /** Where the block begins, or the free blank line; null when nothing is shown. */
  private from: number | null = null;
  private top = 0;
  private press: Press | null = null;

  constructor(private readonly view: EditorView) {
    const { dom, plus, grip, line } = this;
    dom.className = "cm-note-handle";
    // The menu key and the command palette do the same for the block with the cursor.
    dom.setAttribute("aria-hidden", "true");
    dom.hidden = line.hidden = true;
    plus.className = "cm-note-plus";
    grip.className = "cm-note-grip";
    plus.type = grip.type = "button";
    plus.tabIndex = grip.tabIndex = -1;
    plus.title = "블록 넣기";
    grip.title = "누르면 블록 메뉴, 끌면 옮기기";
    plus.append(drawn(PLUS, 2));
    grip.append(drawn(DOTS, 4));
    line.className = "cm-note-drop";
    dom.append(plus, grip, line);
    view.scrollDOM.append(dom);
    on<PointerEvent>(view, view.scrollDOM, "pointermove", (event) => this.hover(event));
    on(view, view.scrollDOM, "pointerleave", () => {
      if (!this.press) this.hide();
    });
    on(view, view.scrollDOM, "scroll", () => this.aim());
    // The selection and the focus stay where they are.
    on(view, dom, "mousedown", (event) => event.preventDefault());
    on<PointerEvent>(view, grip, "pointerdown", (event) => this.take(event));
    on(view, plus, "click", () => this.add());
  }

  update({ docChanged, geometryChanged, viewportChanged, state }: ViewUpdate) {
    if (docChanged || state.readOnly) {
      this.stop();
      this.hide();
    } else if (geometryChanged || viewportChanged) this.place();
  }

  destroy() {
    this.stop();
    this.dom.remove();
  }

  private hover(event: PointerEvent) {
    if (this.press || event.buttons || this.dom.contains(event.target as Node)) return;
    const { view } = this;
    // A diagram can resize before CodeMirror measures it. Trust the line the pointer actually hit.
    const line = event.target instanceof Element && event.target.closest(".cm-line");
    const from =
      line && line.parentElement === view.contentDOM
        ? view.posAtDOM(line)
        : view.elementAtHeight(event.clientY - view.documentTop).from;
    const beside = besideAt(view.state, from);
    if (!beside) return this.hide();
    if (beside.from === this.from) return;
    Object.assign(this, beside);
    this.grip.style.visibility = beside.unit ? "" : "hidden";
    this.place();
  }

  private hide() {
    this.unit = this.from = null;
    this.dom.hidden = true;
  }

  /** Opens the list of blocks to put in. An open syllable is closed first. */
  private add() {
    const { view, from } = this;
    const { doc } = view.state;
    if (from === null) return;
    const open = () =>
      view.state.doc.eq(doc) ? openInsertAt(view, spotAt(view.state, from)) : void refused(view, "changed");
    if (quiet(view)) return open();
    if (composing(view)) closeSyllable();
    whenQuiet(view, () => later(view, open));
  }

  private take(event: PointerEvent) {
    const { view, grip } = this;
    const unit = this.unit && blockAt(view.state, this.unit.from);
    if (event.button || this.press || !unit) return;
    grip.setPointerCapture?.(event.pointerId);
    this.press = {
      pointer: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      now: event.clientY,
      unit,
      seen: seenNow(view.state, unit),
      drags: false,
      among: null,
      seams: [],
      plans: new Map(),
      at: 0,
      scrolls: false,
      ends: [
        on<PointerEvent>(view, document, "pointermove", (event) => this.move(event)),
        on<PointerEvent>(view, document, "pointerup", (event) => this.release(event)),
        on<PointerEvent>(view, document, "pointercancel", () => this.stop()),
        // Before the editor, to which Esc means other things.
        on<KeyboardEvent>(view, document, "keydown", (event) => this.key(event), true),
        on(view, window, "blur", () => this.stop()),
      ],
    };
  }

  private key(event: KeyboardEvent) {
    const { key } = event;
    // The last two open the menu of the block with the cursor.
    if (key !== "Escape" && key !== "ContextMenu" && key !== "F10") return;
    this.stop();
    if (key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
  }

  /** Ends the press, and with it a drag. The block stays where it is. */
  private stop() {
    const { press, grip } = this;
    if (!press) return;
    this.press = null;
    for (const off of press.ends) off();
    if (grip.hasPointerCapture?.(press.pointer)) grip.releasePointerCapture(press.pointer);
    delete this.dom.dataset.drag;
    this.line.hidden = true;
  }

  private move(event: PointerEvent) {
    const { press, view } = this;
    if (press?.pointer !== event.pointerId) return;
    // The release was not heard, or came with another button still down.
    if (!(event.buttons & 1)) return this.stop();
    press.now = event.clientY;
    if (!press.drags) {
      if (Math.hypot(event.clientX - press.x, event.clientY - press.y) <= SLACK) return;
      press.drags = true;
      const begin = () => this.begin(press);
      if (quiet(view)) return begin();
      if (composing(view)) closeSyllable();
      press.ends.push(whenQuiet(view, () => later(view, begin)));
    }
    this.aim();
    if (!press.scrolls) this.scroll();
  }

  private begin(press: Press) {
    if (this.press !== press) return;
    press.among = siblings(this.view.state, press.unit);
    press.seams = seams(this.view.state, press.among);
    if (!press.among.length) press.plans.set(0, { refused: "unread" });
    this.aim();
    this.scroll();
  }

  private release(event: PointerEvent) {
    const { press, view, grip } = this;
    if (press?.pointer !== event.pointerId) return;
    this.stop();
    const { drags, among, plans, at, unit, seen } = press;
    if (!drags) {
      const { left, bottom } = grip.getBoundingClientRect();
      view.state.facet(noteHost)?.menu({ x: left, y: bottom }, blockItems(view, unit));
      return;
    }
    if (!among) return void refused(view, "composing");
    const plan = plans.get(at);
    // Made again for the selection there is now.
    if (plan)
      runBlock(view, (state, unit) => ("refused" in plan ? plan : moveTo(state, unit, among[at] ?? null)), seen);
  }

  /** The height of the boundary above the block `index` of `among`, or below the last one. */
  private boundary(among: readonly Unit[], index: number): number {
    const [above, below] = [among[index - 1], among[index]];
    const bottom = above && this.view.lineBlockAt(above.to).bottom;
    const top = below && this.view.lineBlockAt(below.from).top;
    return ((bottom ?? top ?? 0) + (top ?? bottom ?? 0)) / 2;
  }

  /** Finds the boundary that is nearest to the pointer and shows whether the block can go there. */
  private aim() {
    const { press, view, dom } = this;
    if (!press?.among) return;
    const { among, seams, plans, unit, now } = press;
    const height = (index: number) => this.boundary(among, seams[index] ?? 0);
    const at = seams[nearest(seams.length, height, now - view.documentTop)] ?? 0;
    const plan = plans.get(at) ?? moveTo(view.state, unit, among[at] ?? null);
    plans.set(at, plan);
    press.at = at;
    dom.dataset.drag = "refused" in plan ? "no" : "yes";
    this.place();
  }

  /** Scrolls while a drag is near the upper or lower end, the faster the nearer. */
  private scroll() {
    const { press, view } = this;
    if (!press?.among) return;
    const { scrollDOM } = view;
    const { top, bottom } = scrollDOM.getBoundingClientRect();
    const beyond = Math.min(0, press.now - top - EDGE) + Math.max(0, press.now - bottom + EDGE);
    const before = scrollDOM.scrollTop;
    scrollDOM.scrollTop += Math.max(-EDGE, Math.min(EDGE, beyond)) / 2;
    press.scrolls = scrollDOM.scrollTop !== before;
    // Its `scroll` event looks for the boundary again.
    if (press.scrolls) later(view, () => this.press === press && this.scroll(), 16);
  }

  /** Puts the handle beside its block and the line to where the block goes. */
  private place() {
    if (this.from === null) return;
    this.view.requestMeasure({
      key: this,
      read: () => this.measured(),
      write: (place) => {
        if (!place) return this.hide();
        const { dom, line } = this;
        this.top = place.top;
        dom.style.left = `${place.left}px`;
        dom.style.top = `${place.top}px`;
        dom.hidden = false;
        line.hidden = place.drop === null;
        line.style.width = `${place.width}px`;
        line.style.top = `${place.drop}px`;
      },
    });
  }

  /** All of it in the pixels of the scrolled element, and `drop` from the top of the handle. */
  private measured(): { left: number; top: number; width: number; drop: number | null } | null {
    const { view, from, press } = this;
    if (from === null) return null;
    const { state, scrollDOM, contentDOM, scaleX, scaleY } = view;
    const outer = scrollDOM.getBoundingClientRect();
    const inner = contentDOM.getBoundingClientRect();
    const down = (y: number) => (y - outer.top) / scaleY + scrollDOM.scrollTop;

    const block = view.lineBlockAt(from);
    const types = typeof block.type === "number" ? [block.type] : block.type.map(({ type }) => type);
    let top: number | null = down(view.documentTop + block.top) + 4;
    if (types.includes(BlockType.Text)) {
      const letter = view.coordsAtPos(textStart(state, from), 1);
      top = letter && down((letter.top + letter.bottom) / 2) - HEIGHT / 2;
    }
    // Scrolled out of what is drawn: a drag goes on.
    top ??= press ? this.top : null;
    if (top === null) return null;
    const plan = press?.plans.get(press.at);
    return {
      left: (inner.left - outer.left) / scaleX + scrollDOM.scrollLeft + LEFT,
      top,
      width: inner.width / scaleX - BESIDE,
      drop:
        press?.among && plan && !("refused" in plan)
          ? down(view.documentTop + this.boundary(press.among, press.at)) - top
          : null,
    };
  }
}

export const handles: Extension = plugin((view) => new Handle(view));
