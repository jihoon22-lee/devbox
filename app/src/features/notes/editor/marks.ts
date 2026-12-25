/** Hides the Markdown marks the cursor does not touch. Only drawing: the text stays as it is. */
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import {
  type EditorState,
  type Extension,
  type Line,
  type Range,
  StateEffect,
  type Transaction,
} from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, type PluginValue, type ViewUpdate } from "@codemirror/view";
import { quiet, whenQuiet } from "../../documents/composition";
import { icon } from "../icons";
import { type CalloutKind, calloutKind, calloutOn } from "../markdown/callouts";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { toggleTask } from "../taskBox";
import { front } from "./front";
import { later, on, plugin, SafeWidget, whenReleased } from "./guard";
import { isContainer, LineStarts, type Start } from "./listLines";
import { placed, touches } from "./touch";

interface Span {
  from: number;
  to: number;
}

/** Asks for the marks to be made anew: nothing else says that a composition or a press is over. */
export const refresh = StateEffect.define<null>();
export const asks = (tr: Transaction): boolean => tr.effects.some((effect) => effect.is(refresh));
export const asked = ({ transactions }: ViewUpdate): boolean => transactions.some(asks);

class Bullet extends SafeWidget {
  draw() {
    const dot = document.createElement("span");
    dot.className = "cm-note-column cm-note-bullet";
    dot.textContent = "•";
    return dot;
  }
  same() {
    return true;
  }
  // A press on it is one on the line.
  override owns() {
    return false;
  }
}

/** Stands for `[!말]`. The name of the kind is there when the callout has no title of its own. */
class Callout extends SafeWidget {
  constructor(
    private readonly kind: CalloutKind,
    private readonly named: boolean,
  ) {
    super();
  }
  draw() {
    const around = document.createElement("span");
    around.className = "cm-note-callout-icon";
    around.append(icon(this.kind.icon), this.named ? this.kind.label : "");
    return around;
  }
  same({ kind, named }: this) {
    return named === this.named && kind.icon === this.kind.icon && kind.label === this.kind.label;
  }
  override owns() {
    return false;
  }
}

const listeners = new WeakMap<HTMLElement, (() => void)[]>();

class Box extends SafeWidget {
  constructor(
    private readonly checked: boolean,
    private readonly locked: boolean,
    /** How far the `[` is behind the start of what the box stands for. */
    private readonly offset: number,
  ) {
    super();
  }
  draw(view: EditorView) {
    const around = document.createElement("span");
    around.className = "cm-note-column";
    const box = document.createElement("input");
    box.type = "checkbox";
    // Tab goes on to what the text itself offers; the keyboard ticks a task in its text.
    box.tabIndex = -1;
    box.setAttribute("aria-label", "할 일");
    around.append(box);
    this.redraw(around);
    listeners.set(around, [
      // The cursor stays where it is.
      on(view, box, "mousedown", (event) => event.preventDefault()),
      on(view, box, "click", (event) => {
        const at = view.posAtDOM(around) + Number(around.dataset.offset);
        const change = view.state.readOnly ? null : toggleTask(view.state, at);
        if (change) view.dispatch(change);
        // The box goes back to what the text says.
        else event.preventDefault();
      }),
    ]);
    return around;
  }
  override redraw(around: HTMLElement) {
    const box = around.querySelector("input");
    if (!box) return false;
    box.checked = this.checked;
    box.disabled = this.locked;
    around.dataset.offset = String(this.offset);
    return true;
  }
  same(other: this) {
    return other.checked === this.checked && other.locked === this.locked && other.offset === this.offset;
  }
  override gone(around: HTMLElement) {
    for (const off of listeners.get(around) ?? []) off();
  }
}

/** `lead`: the mark stands in front of the text of its line, hidden or not. */
const lead = { lead: true };
const hidden = Decoration.replace({ hidden: true });
const hiddenLead = Decoration.replace({ hidden: true, ...lead });
const bullet = Decoration.replace({ widget: new Bullet(), hidden: true, ...lead });
const shown = Decoration.mark({ class: "cm-note-mark" });
const shownLead = Decoration.mark({ class: "cm-note-mark", ...lead });
const shownColumn = Decoration.mark({ class: "cm-note-mark cm-note-column", ...lead });
const text = (name: string) => Decoration.mark({ class: `cm-note-${name}` });
const INLINE: Record<string, { look: Decoration; mark: string }> = {
  StrongEmphasis: { look: text("strong"), mark: "EmphasisMark" },
  Emphasis: { look: text("emphasis"), mark: "EmphasisMark" },
  Strikethrough: { look: text("struck"), mark: "StrikethroughMark" },
  InlineCode: { look: text("code"), mark: "CodeMark" },
};
const link = text("link");
const html = text("html");

const HEADING = /^(ATX|Setext)Heading([1-6])$/;
const HTML_BLOCK = /^(HTMLBlock|CommentBlock|ProcessingInstructionBlock)$/;
const HTML_INLINE = /^(HTMLTag|Comment|ProcessingInstruction)$/;
/** The lines the app itself writes into notes, which say nothing to who reads them. `--!>` ends a comment too. */
const APP_LINE = /^\s*<!-- \/?devbox:(insert|api-response|summary)\b(?:(?!--!?>).)*-->\s*$/;
/** A character that is seen when it stands alone. The marks inside a link's text may be hidden themselves. */
const SEEN = /[^\s\p{C}\p{Default_Ignorable_Code_Point}\u2800*_~`\\[\]]/u;

/** The address of a link. One in the text it shows is a `URL` for the parser too. */
export function addressOf(node: SyntaxNode): SyntaxNode | undefined {
  const closing = node.getChildren("LinkMark")[1];
  return closing && node.getChildren("URL").find(({ from }) => from >= closing.to);
}
/** Whether a `URL` is a link by itself. Plain brackets around it are a link for the parser only. */
export function isBare({ parent }: SyntaxNode): boolean {
  if (parent?.name !== "Link") return parent?.name !== "Image";
  return !addressOf(parent) && !parent.getChild("LinkLabel");
}

/** What one line gets once all nodes over it are known. */
interface Drawn {
  line: Line;
  containers: SyntaxNode[];
  classes: string[];
  /** The end of the `#`s it begins with and the blanks behind them. */
  heading?: number;
}

function draw(
  state: EditorState,
  tree: ReturnType<typeof syntaxTree>,
  ranges: readonly Span[],
  skip?: Span,
): Range<Decoration>[] {
  const { doc } = state;
  const body = state.field(front, false) ?? frontEnd(doc);
  const out: Range<Decoration>[] = [];
  const add = (decoration: Decoration, from: number, to = from) => {
    if (!skip || from > skip.to || to < skip.from) out.push(decoration.range(from, to));
  };
  const lines = new Map<number, Drawn>();
  const lineAt = (at: number): Drawn => {
    const line = doc.lineAt(at);
    let drawn = lines.get(line.from);
    if (!drawn) lines.set(line.from, (drawn = { line, containers: [], classes: [] }));
    return drawn;
  };
  /** Hides `from`..`to`, or shows it dimly. A plugin may not hide a line break. */
  const mark = (from: number, to: number, open: boolean) => {
    for (let at = from; at < to; ) {
      const end = Math.min(to, doc.lineAt(at).to);
      if (end > at) add(open ? shown : hidden, at, end);
      at = end + 1;
    }
  };

  /** The end of the range before: two visible ranges can meet inside one node, or one line. */
  let done = -1;
  for (const { from: first, to: last } of ranges) {
    /** The lines of the node that this range shows and none before it did. */
    const each = (from: number, to: number, run: (drawn: Drawn) => void) => {
      for (let at = Math.max(from, first); at <= Math.min(to, last); ) {
        const drawn = lineAt(at);
        if (Math.max(drawn.line.from, from) > done) run(drawn);
        at = drawn.line.to + 1;
      }
    };
    const enter = (node: SyntaxNode): boolean => {
      const { name, from, to } = node;
      const known = from <= done;
      if (isContainer(name)) {
        const line = doc.lineAt(from);
        const callout =
          name === "Blockquote" && node.parent?.type.isTop && !known && line.to >= first ? calloutOn(line.text) : null;
        if (callout) {
          const widget = new Callout(calloutKind(callout.word), !callout.title);
          const look = touches(state, line.from, line.to)
            ? shownLead
            : Decoration.replace({ widget, hidden: true, ...lead });
          add(look, line.from + callout.from, line.from + callout.to);
        }
        each(from, to, (drawn) => drawn.containers.push(node));
        return true;
      }
      const heading = HEADING.exec(name);
      if (heading) {
        const looks = ["cm-note-heading", `cm-note-h${heading[2]}`];
        const marks = node.getChildren("HeaderMark");
        const [opening] = marks;
        const closing = marks.at(-1);
        if (!opening || !closing) return true;
        if (heading[1] === "Setext") {
          const under = doc.lineAt(closing.from);
          // While the underline is being typed the text above it does not jump.
          if (!touches(state, under.from, under.to))
            each(from, under.from - 1, (drawn) => drawn.classes.push(...looks));
          if (!known) add(shown, closing.from, closing.to);
          return true;
        }
        if (known) return true;
        const drawn = lineAt(from);
        drawn.classes.push(...looks);
        const { line } = drawn;
        const blanks = /^[ \t]*/.exec(doc.sliceString(opening.to, line.to))?.[0].length ?? 0;
        drawn.heading = opening.to + blanks;
        if (closing.from > drawn.heading) {
          const before = doc.sliceString(drawn.heading, closing.from).trimEnd().length;
          mark(drawn.heading + before, line.to, touches(state, line.from, line.to));
        }
        return true;
      }
      if (name === "FencedCode" || name === "CodeBlock") {
        each(from, to, (drawn) => drawn.classes.push("cm-note-block"));
        return false;
      }
      if (HTML_BLOCK.test(name)) {
        each(from, to, ({ line, classes }) => {
          classes.push("cm-note-source");
          const at = Math.max(from, line.from);
          if (APP_LINE.test(line.text.slice(at - line.from)) && !touches(state, line.from, line.to))
            add(hidden, at, line.to);
        });
        return false;
      }
      if (name === "Image" || name === "Table" || name === "LinkReference") return false;
      if (known) return true;

      const open = touches(state, from, to);
      const inline = INLINE[name];
      if (inline) {
        add(inline.look, from, to);
        for (const { from, to } of node.getChildren(inline.mark)) mark(from, to, open);
      } else if (HTML_INLINE.test(name)) {
        add(html, from, to);
        return false;
      } else if (name === "HorizontalRule") {
        if (!open) lineAt(from).classes.push("cm-note-rule");
        mark(from, to, open);
      } else if (name === "Escape") mark(from, from + 1, open);
      else if (name === "WikiLink") {
        // The text of a link with an address shows it as it is written. Any brackets are a link for the parser.
        for (let outer = node.parent; outer; outer = outer.parent)
          if (outer.name === "Link" && addressOf(outer)) return true;
        const [opening, closing] = node.getChildren("WikiLinkMark");
        if (!opening || !closing || !SEEN.test(doc.sliceString(opening.to, closing.from))) return true;
        add(link, from, to);
        mark(from, opening.to, open);
        mark(closing.from, to, open);
      } else if (name === "Link") {
        const [opening, closing] = node.getChildren("LinkMark");
        // `[중요]` and `a[i][j]` are links for the parser too. With no address in the text it stays as it is.
        if (!opening || !closing || !addressOf(node)) return true;
        if (!SEEN.test(doc.sliceString(opening.to, closing.from))) return true;
        add(link, from, to);
        mark(opening.from, opening.to, open);
        mark(closing.from, to, open);
      } else if (name === "URL" && isBare(node)) {
        if (/^https?:/i.test(doc.sliceString(from, Math.min(to, from + 6)))) add(link, from, to);
      }
      return true;
    };
    // The front matter is no Markdown, whatever its lines look like.
    each(first, Math.min(last, body - 1), ({ classes }) => classes.push("cm-note-source"));
    if (last >= body)
      tree.iterate({
        from: Math.max(first, body),
        to: last,
        enter: (node) => node.type.isTop || (node.to >= body && (node.from < body || enter(node.node))),
      });
    done = last;
  }

  const reader = new LineStarts(doc);
  for (const drawn of lines.values()) {
    const { line, containers, classes, heading } = drawn;
    const { starts, columns, marks, quotes } = reader.read(line, containers);
    for (const start of starts) leading(state, line, start, start === starts.at(-1) && heading === undefined, add);
    if (heading !== undefined) {
      const from = starts.at(-1)?.to ?? line.from;
      if (heading > from) add(touches(state, line.from, line.to) ? shownLead : hiddenLead, from, heading);
    }
    const style = indentation(columns, marks, quotes);
    if (style) classes.push("cm-note-indented");
    if (classes.length)
      add(Decoration.line({ class: classes.join(" "), attributes: style ? { style } : {} }), line.from);
  }
  return out;
}

/** `last`: the text of the line begins behind it. */
function leading(
  state: EditorState,
  line: Line,
  start: Start,
  last: boolean,
  add: (decoration: Decoration, from: number, to: number) => void,
) {
  const { kind, from, to, end, box } = start;
  if (kind === "quote") add(touches(state, line.from, line.to) ? shownLead : hiddenLead, from, to);
  // At their end the text begins. In front of a mark they show there too: a syllable typed between two
  // hidden parts would go to the line above.
  else if (kind === "indent") add(touches(state, from, last ? to - 1 : to) ? shownLead : hiddenLead, from, to);
  else if (kind === "number") add(shownColumn, from, to);
  // Hidden while the cursor stands right behind the blanks: that is where the text begins.
  else if (touches(state, from, Math.max(end, to - 1))) add(shownColumn, from, to);
  else if (box === undefined) add(bullet, from, to);
  else {
    const widget = new Box(/x/i.test(state.sliceDoc(box, box + 3)), state.readOnly, box - from);
    add(Decoration.replace({ widget, hidden: true, ...lead }), from, to);
  }
}

/** The style of a line in lists and quotes: a column is 24px wide, a quote 15px with its line of 3px. */
function indentation(columns: number, marks: number, quotes: readonly number[]): string {
  if (!columns && !quotes.length) return "";
  const indent = (before: number, outer: number) => before * 24 + (before ? 6 : 0) + outer * 15;
  const lines = quotes.map(
    (before, outer) =>
      `linear-gradient(var(--note-line), var(--note-line)) ${indent(before, outer)}px 0 / 3px 100% no-repeat`,
  );
  return [
    `--note-indent: ${indent(columns, quotes.length)}px`,
    `text-indent: ${-24 * marks}px`,
    // A callout has a colour behind its lines.
    ...(lines.length ? [`background: ${lines.join(", ")} var(--note-fill, transparent)`] : []),
  ].join("; ");
}

/** What a line in `ranges` is drawn with, all of it inline or for a whole line. `skip`: gets nothing. */
export const markRanges = (state: EditorState, ranges: readonly Span[], skip?: Span): Range<Decoration>[] =>
  draw(state, syntaxTree(state), ranges, skip);

/** The marks in front of the text of the line at `pos`, whether hidden or not. */
export function leads(state: EditorState, pos: number): Span[] {
  const { from, to } = state.doc.lineAt(pos);
  // At a key the parser may not have come as far as the cursor.
  const tree = ensureSyntaxTree(state, to, 50) ?? syntaxTree(state);
  return draw(state, tree, [{ from, to }])
    .filter(({ value }) => value.spec.lead)
    .sort((a, b) => a.from - b.from);
}

/**
 * What is drawn after an update. `make` draws anew, but not everywhere: the line that is composed in keeps
 * what it has, because an element made anew there would end the syllable. So does what lies behind the
 * place the parser has come to, or the marks there would flash at every key.
 */
export function renewed(
  drawn: DecorationSet,
  { view, state, changes }: ViewUpdate,
  make: (skip?: Span) => Range<Decoration>[],
): DecorationSet {
  const line = quiet(view) ? undefined : state.doc.lineAt(state.selection.main.head);
  const read = syntaxTree(state).length;
  const known = read < Math.min(state.doc.length, view.viewport.to) ? read : state.doc.length + 1;
  const composingLine = (from: number, to: number) => !!line && from <= line.to && to >= line.from;
  return drawn.map(changes).update({
    filter(from, to, value) {
      if (composingLine(from, to)) return true;
      if (from < known) return false;
      if (!(value.spec.widget instanceof Callout)) return true;
      const title = state.doc.lineAt(from);
      return !touches(state, title.from, title.to);
    },
    add: make(line).filter(({ from, to }) => from < known && !composingLine(from, to)),
    sort: true,
  });
}

class Drawing implements PluginValue {
  decorations: DecorationSet;
  /** A button is down: what is drawn stays, or the text would move away under the pointer. */
  private held = false;
  private waiting = false;

  constructor(private readonly view: EditorView) {
    this.decorations = Decoration.set(markRanges(view.state, view.visibleRanges), true);
  }

  update(update: ViewUpdate) {
    const { view, state, startState, docChanged, viewportChanged, selectionSet } = update;
    const parsed = syntaxTree(state) !== syntaxTree(startState);
    const changed = docChanged || viewportChanged || selectionSet || parsed || state.readOnly !== startState.readOnly;
    if (!changed && !asked(update)) return;
    if (this.held && !docChanged && !viewportChanged) return;
    if (!quiet(view)) this.afterComposing();
    this.decorations = renewed(this.decorations, update, (skip) => markRanges(state, view.visibleRanges, skip));
  }

  private afterComposing() {
    if (this.waiting) return;
    this.waiting = true;
    const over = () => {
      this.waiting = false;
    };
    whenQuiet(
      this.view,
      () => {
        over();
        // The edit view may be gone by then.
        if (this.view.plugin(drawing) === this) this.view.dispatch({ effects: refresh.of(null) });
      },
      over,
    );
  }

  /**
   * Keeps the marks as they are until the button is released. `released` then says where the cursor goes,
   * from what was hidden when it was pressed.
   */
  hold(released: (hidden: DecorationSet) => { anchor: number } | undefined) {
    if (this.held) return;
    this.held = true;
    const { view, decorations } = this;
    whenReleased(view, () => {
      this.held = false;
      // After CodeMirror has taken the release in.
      later(view, () => {
        if (view.plugin(drawing) !== this) return;
        const selection = quiet(view) ? released(decorations) : undefined;
        view.dispatch({ selection, effects: refresh.of(null), userEvent: selection && "select.pointer" });
      });
    });
  }
}

export const drawing = plugin((view) => new Drawing(view), { decorations: (value) => value.decorations });

export const marks: Extension = [placed, front, drawing];
