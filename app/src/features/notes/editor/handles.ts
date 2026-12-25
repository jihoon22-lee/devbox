/** The handle on the left of the block under the pointer: a press opens the block's menu, a drag moves the block. */
import type { EditorState, Extension } from "@codemirror/state";
import { BlockType, type EditorView, type PluginValue, type ViewUpdate } from "@codemirror/view";
import { composing, quiet, whenQuiet } from "../../documents/composition";
import { moveTo } from "../blocks/move";
import type { Planned } from "../blocks/plan";
import { blockItems, refused, runBlock, type SeenBlock, seenNow } from "../blocks/run";
import { siblings, type Unit, unitAt } from "../blocks/unit";
import { textStart } from "./caret";
import { later, noteHost, on, plugin } from "./guard";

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

const SVG = "http://www.w3.org/2000/svg";
/** Two columns of three dots. */
function dots(): SVGElement {
  const svg = document.createElementNS(SVG, "svg");
  const path = document.createElementNS(SVG, "path");
  svg.setAttribute("viewBox", "0 0 24 24");
  path.setAttribute("d", "M9 5h.01M9 12h.01M9 19h.01M15 5h.01M15 12h.01M15 19h.01");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", "4");
  path.setAttribute("stroke-linecap", "round");
  svg.append(path);
  return svg;
}

/** The block at `pos` that has a handle, as far as the note is parsed by now. */
function blockAt(state: EditorState, pos: number): Unit | null {
  const unit = state.readOnly ? null : unitAt(state, pos, 0);
  return unit && unit !== "unread" && unit.kind !== "front" ? unit : null;
}

/** Leaves the field with an open syllable and comes back. The browser closes the syllable, and the text keeps it. */
function closeSyllable() {
  const field = document.activeElement as HTMLElement | null;
  field?.blur();
  field?.focus({ preventScroll: true });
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
  /** What a release does at each boundary that the pointer came to: the first is above all of `among`. */
  plans: Map<number, Planned>;
  at: number;
  scrolls: boolean;
  ends: (() => void)[];
}

class Handle implements PluginValue {
  private readonly dom = document.createElement("div");
  private readonly grip = document.createElement("button");
  private readonly line = document.createElement("div");
  private unit: Unit | null = null;
  private top = 0;
  private press: Press | null = null;

  constructor(private readonly view: EditorView) {
    const { dom, grip, line } = this;
    dom.className = "cm-note-handle";
    // The menu key does the same for the block with the cursor.
    dom.setAttribute("aria-hidden", "true");
    dom.hidden = line.hidden = true;
    grip.className = "cm-note-grip";
    grip.type = "button";
    grip.tabIndex = -1;
    grip.title = "누르면 블록 메뉴, 끌면 옮기기";
    grip.append(dots());
    line.className = "cm-note-drop";
    dom.append(grip, line);
    view.scrollDOM.append(dom);
    on<PointerEvent>(view, view.scrollDOM, "pointermove", (event) => this.hover(event));
    on(view, view.scrollDOM, "pointerleave", () => {
      if (!this.press) this.hide();
    });
    on(view, view.scrollDOM, "scroll", () => this.aim());
    // The selection and the focus stay where they are.
    on(view, dom, "mousedown", (event) => event.preventDefault());
    on<PointerEvent>(view, grip, "pointerdown", (event) => this.take(event));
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
    const { from } = view.elementAtHeight(event.clientY - view.documentTop);
    const unit = blockAt(view.state, from);
    if (!unit) return this.hide();
    if (unit.from === this.unit?.from) return;
    this.unit = unit;
    this.place();
  }

  private hide() {
    this.unit = null;
    this.dom.hidden = true;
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
    const { among, plans, unit, now } = press;
    const at = nearest(among.length + 1, (index) => this.boundary(among, index), now - view.documentTop);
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
    if (!this.unit) return;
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
    const { view, unit, press } = this;
    if (!unit) return null;
    const { state, scrollDOM, contentDOM, scaleX, scaleY } = view;
    const outer = scrollDOM.getBoundingClientRect();
    const inner = contentDOM.getBoundingClientRect();
    const down = (y: number) => (y - outer.top) / scaleY + scrollDOM.scrollTop;

    const block = view.lineBlockAt(unit.from);
    const types = typeof block.type === "number" ? [block.type] : block.type.map(({ type }) => type);
    let top: number | null = down(view.documentTop + block.top) + 4;
    if (types.includes(BlockType.Text)) {
      const letter = view.coordsAtPos(textStart(state, unit.from), 1);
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
