/** Draws blocks and front matter, replacing text or styling lines, and hides folded ranges. */
import { syntaxTree } from "@codemirror/language";
import {
  type ChangeDesc,
  EditorSelection,
  type EditorState,
  type Extension,
  MapMode,
  Prec,
  type Range,
  RangeSet,
  RangeValue,
  type Text,
  type Transaction,
} from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView } from "@codemirror/view";
import { documentId } from "../../documents/editorLayer";
import { span } from "../blocks/unit";
import { noteParser, type SyntaxNode } from "../markdown/language";
import { callout } from "./drawn/callout";
import { code } from "./drawn/code";
import { DatabaseBox, database, databaseRange } from "./drawn/database";
import { diagram } from "./drawn/diagram";
import { picture } from "./drawn/picture";
import { front as properties, rowNote } from "./drawn/properties";
import { type Fold, foldOf, folds, holds, setFold } from "./folds";
import { front } from "./front";
import { atoms, drawn, drawnInline, field, inlinePoint, keys } from "./guard";
import { held } from "./held";
import { asks } from "./marks";
import { table } from "./table/grid";
import { enterTable } from "./table/keys";
import { attached } from "./table/read";
import { entered, placed } from "./touch";

/**
 * A top-level block. `from` and `to` are whole lines, and `text` is theirs, made when it is first read. A place
 * of `node` less `shift` is one in `text`. The front matter is named "FrontMatter" and has the node of the note.
 */
export interface Seen {
  name: string;
  from: number;
  to: number;
  readonly text: string;
  node: SyntaxNode;
  shift: number;
}

/** Draws one kind of block. Null for any other kind, and for a block that is to be seen as it is written. */
export interface Drawer {
  /** Replaces the source even with a cursor inside it. */
  closed?(state: EditorState, seen: Seen): boolean;
  enter?(view: EditorView, from: number, side: "above" | "below"): boolean;
  draw(state: EditorState, seen: Seen): readonly Range<Decoration>[] | null;
}

/** They are asked in order, and the first answer is taken. */
export const drawers: readonly Drawer[] = [properties, callout, picture, diagram, database, code, table];

// Carry the responsible drawer with a replacement even beyond the parsed prefix.
const fixed = new WeakMap<Decoration, Drawer>();

class Block implements Seen {
  private made?: string;
  constructor(
    private readonly doc: Text,
    readonly name: string,
    readonly from: number,
    readonly to: number,
    readonly node: SyntaxNode,
    readonly shift: number,
  ) {}
  get text(): string {
    return (this.made ??= this.doc.sliceString(this.from, this.to));
  }
}

/** The place of a block that is drawn. What is typed at an end of it belongs to it. */
class Part extends RangeValue {
  override startSide = -1;
  override endSide = 1;
}
const part = new Part();

interface Span {
  from: number;
  to: number;
}

interface Screen {
  /** Callout lines and copy buttons have no height. Other widgets still participate in layout. */
  inline: DecorationSet;
  points: DecorationSet;
  /** Decorations that replace whole blocks, also used as atomic ranges. */
  whole: DecorationSet;
  /** Where the drawn blocks are. */
  parts: RangeSet<Part>;
  /** All closed folds, then those hiding text outside the selection and other closed folds. */
  closed: readonly Fold[];
  hidden: readonly Fold[];
  /** Closed folds kept visible by the current selection, including nested ones. */
  revealed: readonly Fold[];
  search: boolean;
  folded: DecorationSet;
  /** What it was made from: the tree, the start of the last block that may be cut, the end of the front matter. */
  tree: ReturnType<typeof syntaxTree> | null;
  known: number;
  body: number;
  selection: EditorSelection;
}
const EMPTY: Screen = {
  inline: Decoration.none,
  points: Decoration.none,
  whole: Decoration.none,
  parts: RangeSet.empty,
  closed: [],
  hidden: [],
  revealed: [],
  search: false,
  folded: Decoration.none,
  tree: null,
  known: 0,
  body: 0,
  selection: EditorSelection.single(0),
};

const ALL = Number.POSITIVE_INFINITY;
/** The longest block that is read apart from the note, in letters. */
const APART = 32 * 1024;
const hide = Decoration.replace({});
const replaces = ({ value, from, to }: Range<Decoration>) => !!value.spec.block && value.point && from < to;

/** What is drawn anew: the decorations of the blocks that begin in `cuts`. */
class Fresh {
  readonly inline: Range<Decoration>[] = [];
  readonly points: Range<Decoration>[] = [];
  readonly whole: Range<Decoration>[] = [];
  readonly parts: Range<Part>[] = [];
  readonly closed = new Map<number, Fold>();
  readonly cuts: Span[] = [];
  constructor(
    private readonly state: EditorState,
    private readonly checkFolds = true,
  ) {}

  block(name: string, { from, to }: Span, node: SyntaxNode, shift: number) {
    const seen = new Block(this.state.doc, name, from, to, node, shift);
    for (const drawer of drawers) {
      const found = drawer.draw(this.state, seen);
      if (!found) continue;
      const closed = drawer.closed?.(this.state, seen);
      for (const range of found) {
        if (replaces(range)) {
          if (closed) fixed.set(range.value, drawer);
          this.whole.push(range);
        } else if ((drawer === callout || drawer === code) && inlinePoint(range)) this.inline.push(range);
        else this.points.push(range);
      }
      this.parts.push(part.range(from, to));
      return;
    }
  }
  /** A block of the note's own tree. */
  node(node: SyntaxNode) {
    const lines = span(this.state.doc, node);
    this.block(node.name, lines, node, lines.from);
    if (this.checkFolds) this.fold(node);
  }
  fold(node: SyntaxNode) {
    const fold = foldOf(this.state, node, true);
    if (fold) this.closed.set(fold.at, fold);
  }
  has(at: number, through = at) {
    const cut = this.cuts[firstEndingAt(this.cuts, at + 1)];
    return !!cut && cut.from <= through;
  }
}

/** The end of the last line of the front matter; -1 without one. */
const frontTo = (doc: Text, body: number) => (body && doc.sliceString(body - 1, body) === "\n" ? body - 1 : body || -1);

function knownTo(doc: Text, tree: ReturnType<typeof syntaxTree>, body: number): number {
  if (tree.length >= doc.length) return ALL;
  const last = tree.topNode.lastChild;
  return last && last.from >= body ? doc.lineAt(last.from).from : body;
}

/**
 * The first block to draw again for a change at `at`: the one in front of the block that is nearest to it. Null
 * when that is the first one of the note, or none.
 */
function before(doc: Text, top: SyntaxNode, at: number, body: number): SyntaxNode | null {
  const above = top.childBefore(doc.lineAt(at).to + 1)?.prevSibling;
  return above && above.from >= body ? above : null;
}
function firstOf(top: SyntaxNode, body: number): SyntaxNode | null {
  let node = top.childAfter(body);
  while (node && node.from < body) node = node.nextSibling;
  return node;
}

/** Sorted, and those that meet as one. */
function merged(spans: Span[]): Span[] {
  const found: Span[] = [];
  for (const { from, to } of spans.sort((a, b) => a.from - b.from)) {
    const last = found.at(-1);
    if (last && from <= last.to) last.to = Math.max(last.to, to);
    else found.push({ from, to });
  }
  return found;
}

/**
 * Draws the blocks at `spans` again, and on until one comes that is the same as before. `same`: whether the
 * block that begins at a place was there before, with the same name and length.
 */
function draw(fresh: Fresh, state: EditorState, made: Screen, spans: Span[], same: (node: SyntaxNode) => boolean) {
  const { doc } = state;
  const { known, body } = made;
  const top = (made.tree as ReturnType<typeof syntaxTree>).topNode;
  const end = frontTo(doc, body);
  if (spans.some(({ from }) => from <= end)) {
    fresh.cuts.push({ from: 0, to: body || 1 });
    fresh.block("FrontMatter", { from: 0, to: end }, top, 0);
  }
  /** Where the last cut ended, and the block there. */
  let done = body;
  let next: SyntaxNode | null = firstOf(top, body);
  for (const { from, to } of spans) {
    // A change of the front matter may be one of the blocks behind it: to the parser it is text as well.
    // One behind what is parsed may have cut the last block that is whole.
    let node = before(doc, top, Math.max(Math.min(from, known), body), body);
    let start = node ? doc.lineAt(node.from).from : done;
    if (!node || start < done) [node, start] = [next, done];
    let stop = known;
    for (; node; node = node.nextSibling) {
      const at = doc.lineAt(node.from).from;
      if (at >= known) break;
      if (at > to && same(node)) {
        stop = at;
        break;
      }
      fresh.node(node);
    }
    fresh.cuts.push({ from: start, to: stop });
    if (stop === known) return;
    [done, next] = [stop, node];
  }
}

/** First interval ending at or after pos. Hidden folds and redraw spans are disjoint and in order. */
export function firstEndingAt(intervals: readonly Span[], pos: number): number {
  let low = 0;
  let high = intervals.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (intervals[mid]!.to < pos) low = mid + 1;
    else high = mid;
  }
  return low;
}

/** For folds in order only the first selection ending past the visible line can open each fold. */
function heldBy({ selection: { ranges }, search }: Screen) {
  let next = 0;
  return (fold: Fold) => {
    while (next < ranges.length && ranges[next]!.to <= fold.from) next++;
    return next < ranges.length && holds(fold, ranges[next]!, search);
  };
}

function visibility(closed: readonly Fold[], made: Screen, before?: Screen) {
  const held = heldBy(made);
  if (before && before.closed === closed && before.revealed.every(held)) {
    const { hidden, revealed, folded } = before;
    const enters = made.selection.ranges.some((range) => {
      // A search opens everything it crosses. Other selections open only at their ends.
      const first = hidden[firstEndingAt(hidden, range.from + (range.empty ? 0 : 1))];
      if (first && holds(first, range, made.search)) return true;
      if (range.empty || made.search) return false;
      const last = hidden[firstEndingAt(hidden, range.to)];
      return last && holds(last, range);
    });
    if (!enters) return { hidden, revealed, folded };
  }
  const opens = heldBy(made);
  const hidden: Fold[] = [];
  const revealed: Fold[] = [];
  let until = -1;
  for (const fold of closed) {
    if (fold.to === fold.from || fold.at <= until) continue;
    if (opens(fold)) revealed.push(fold);
    else {
      hidden.push(fold);
      until = fold.to;
    }
  }
  const folded = Decoration.set(hidden.map(({ from, to }) => hide.range(from, to)));
  return { hidden, revealed, folded };
}

/** What a state is drawn from. */
function basis(state: EditorState): Screen {
  const tree = syntaxTree(state);
  const body = state.field(front);
  return { ...EMPTY, tree, body, known: knownTo(state.doc, tree, body), selection: state.selection };
}

// Weakly key initial screens by Text: two with drawn parts or closed folds, two plain.
// Drop the id from both caches on replacement. Neither cache holds a view or an edit layer.
const recent = new Map<string, WeakMap<Text, { inputs: unknown[]; screen: Screen }>>();
const plain: typeof recent = new Map();

function create(state: EditorState): Screen {
  const made = basis(state);
  const id = state.facet(documentId);
  if (!id) return build(state, made);
  const cell = state.field(held, false);
  const row = state.field(rowNote, false);
  const inputs = [made.tree, made.body, state.readOnly, state.field(folds), state.field(placed), cell, row];
  const previous = (recent.get(id) ?? plain.get(id))?.get(state.doc);
  const same = previous && inputs.every((input, index) => previous.inputs[index] === input);
  const screen = same && made.selection.eq(previous.screen.selection, true) ? previous.screen : build(state, made);
  recent.delete(id);
  plain.delete(id);
  const cache = screen.parts === RangeSet.empty && !screen.closed.length ? plain : recent;
  cache.set(id, new WeakMap([[state.doc, { inputs, screen }]]));
  if (cache.size > 2) cache.delete(cache.keys().next().value!);
  return screen;
}

function build(state: EditorState, made: Screen): Screen {
  const fresh = new Fresh(state);
  draw(fresh, state, made, [{ from: 0, to: state.doc.length }], () => false);
  const closed = [...fresh.closed.values()];
  return {
    ...made,
    inline: Decoration.set(fresh.inline, true),
    points: Decoration.set(fresh.points, true),
    whole: Decoration.set(fresh.whole, true),
    parts: RangeSet.of(fresh.parts, true),
    closed,
    ...visibility(closed, made),
  };
}

/** Behind what the parser has come to only the drawn blocks whose text has changed are read, each by itself. */
function readApart(fresh: Fresh, state: EditorState, parts: RangeSet<Part>, known: number, changed: readonly Span[]) {
  const { doc } = state;
  const found: Span[] = [];
  for (const { from, to } of changed)
    parts.between(Math.max(from, known), Math.max(to, known), (from, to) => {
      if (from >= known) found.push({ from: doc.lineAt(from).from, to: doc.lineAt(to).to });
    });
  for (const { from, to } of merged(found)) {
    if (to - from > APART) continue;
    const top = noteParser.parse(doc.sliceString(from, to)).topNode;
    fresh.cuts.push({ from, to: to + 1 });
    for (let node = top.firstChild; node; node = node.nextSibling) {
      const lines = { from: doc.lineAt(from + node.from).from, to: Math.min(to, span(doc, moved(node, from)).to) };
      fresh.block(node.name, lines, node, lines.from - from);
    }
  }
}
/** A node of a piece that begins at `by`, as far as `span` asks. */
const moved = ({ name, from, to }: SyntaxNode, by: number) => ({ name, from: from + by, to: to + by }) as SyntaxNode;

/** The folds that are closed after a change. Those with nothing drawn again in them and right below stay. */
function closedAfter(value: Screen, made: Screen, tr: Transaction, fresh: Fresh): Fold[] {
  const { state, changes } = tr;
  const { doc } = state;
  const { closed } = fresh;
  const opened = new Set(
    tr.effects.filter((effect) => effect.is(setFold) && !effect.value.closed).map(({ value }) => value.at),
  );
  for (const fold of value.closed) {
    const at = tr.docChanged ? changes.mapPos(fold.at, 1, MapMode.TrackAfter) : fold.at;
    if (at === null || opened.has(at)) continue;
    let is = fold;
    // Outside the change both line boundaries move by the same amount. A change
    // touching either boundary can join lines, so check those in the new document.
    if (tr.docChanged && changes.touchesRange(fold.at, fold.to)) {
      const line = doc.lineAt(at);
      if (line.from !== at) continue;
      is = { ...fold, at, from: line.to, to: doc.lineAt(changes.mapPos(fold.to, 1)).to };
    } else if (at !== fold.at) {
      const shift = at - fold.at;
      is = { ...fold, at, from: fold.from + shift, to: fold.to + shift };
    }
    if (at < made.known) {
      const own = closed.get(at);
      if (!own && !fresh.has(at)) {
        // One that ends where the parser has come to may end elsewhere by now, and one with nothing to hide
        // tells no end.
        const touched = is.to === is.from || is.to + 1 >= made.known || fresh.has(at, is.to + 1);
        const node = touched ? made.tree?.topNode.childAfter(at) : null;
        if (node) fresh.fold(node);
        else closed.set(at, is);
      }
      // The next heading may come where the parser has not been yet.
      const now = closed.get(at);
      if (now && now.to >= made.known && now.to < is.to) closed.set(at, { ...now, to: is.to });
    } else closed.set(at, is);
  }
  return [...closed.values()].sort((a, b) => a.at - b.at);
}

function update(value: Screen, tr: Transaction): Screen {
  // While a button is down what is drawn stays, or the text would move away under the pointer. The marks ask
  // for it with the release.
  if (tr.isUserEvent("select.pointer") && !tr.docChanged && !asks(tr)) return value;
  const { state, startState, changes } = tr;
  if (state.readOnly !== startState.readOnly || state.field(rowNote, false) !== startState.field(rowNote, false))
    return create(state);
  const made = basis(state);
  const { known, body, selection } = made;
  const set = tr.effects.filter((effect) => effect.is(setFold));
  made.search = tr.selection
    ? tr.isUserEvent("select.search")
    : !tr.docChanged && !set.length && value.search && selection.eq(value.selection);
  const checkFolds = tr.docChanged || !!set.length || made.tree !== value.tree;
  const focus = state.field(held, false),
    prior = startState.field(held, false);
  const same = focus === prior && !checkFolds && made.search === value.search && selection.eq(value.selection);
  if (same && state.field(placed) === startState.field(placed, false)) return value;

  const changed: Span[] = [];
  changes.iterChangedRanges((_from, _to, from, to) => changed.push({ from, to }));
  const at = (pos: number): Span => ({ from: pos, to: pos });
  const cursors = selection.ranges.flatMap(({ from, to }) => [at(from), at(to)]);
  const former = value.selection.ranges.flatMap(({ from, to }) => [at(changes.mapPos(from)), at(changes.mapPos(to))]);
  const spans = [...changed, ...cursors, ...former, ...set.map((effect) => at(effect.value.at))];
  if (focus) spans.push(at(focus.from));
  if (prior) spans.push(at(changes.mapPos(prior.from, 1)));
  const was = value.known === ALL ? ALL : changes.mapPos(value.known, -1);
  if (was < known) spans.push({ from: was, to: Math.min(known, state.doc.length) });
  const end = changes.mapPos(value.body, -1);
  if (body !== end) spans.push({ from: 0, to: Math.max(body, end) });

  const fresh = new Fresh(state, checkFolds);
  let back: ChangeDesc | undefined;
  draw(fresh, state, made, merged(spans), (node) => {
    const from = tr.docChanged ? (back ??= changes.invertedDesc).mapPos(node.from, 1) : node.from;
    if (from < value.body || from >= value.known) return false;
    const old = value.tree?.topNode.childAfter(from);
    // A table's text may be identical while a list or quote now ends immediately above it.
    if (
      node.name === "Table" &&
      old &&
      attached(old, startState.doc.lineAt(old.from).from) !== attached(node, state.doc.lineAt(node.from).from)
    )
      return false;
    return old?.from === from && old.name === node.name && old.to - old.from === node.to - node.from;
  });

  const carried = value.parts.map(changes);
  const whole = value.whole.map(changes);
  /** A picture replaces one line. Its paragraph can start much earlier. */
  const opened = new Set<number>();
  if (known < ALL) {
    readApart(fresh, state, carried, known, merged(changed));
    // Reuse the parsed body, even when the definition exceeds APART.
    const retained = new Set<number>();
    for (const { from: pos } of [...cursors, ...former])
      if (pos >= known)
        whole.between(pos, pos, (from, to, value) => {
          if (from < known) return;
          const widget = value.spec.widget;
          if (widget instanceof DatabaseBox) {
            if (retained.has(from) || fresh.has(from)) return;
            retained.add(from);
            const range = databaseRange(state, from, to, widget.source, widget.id);
            fixed.set(range.value, database);
            fresh.whole.push(range);
            fresh.parts.push(part.range(from, to));
          } else if (!fixed.has(value) && entered(state, from, to)) opened.add(from);
        });
    for (const from of retained) fresh.cuts.push({ from, to: from + 1 });
    if (retained.size) fresh.cuts.sort((a, b) => a.from - b.from);
  }
  const bounds = { filterFrom: ALL, filterTo: 0 };
  for (const { from, to } of [...fresh.cuts, ...[...opened].map(at)]) {
    bounds.filterFrom = Math.min(bounds.filterFrom, from);
    bounds.filterTo = Math.max(bounds.filterTo, Math.min(to, state.doc.length));
  }
  const stays = (from: number) => !fresh.has(from);
  const kept = (from: number) => stays(from) && !opened.has(from);
  const closed =
    checkFolds && (value.closed.length || fresh.closed.size) ? closedAfter(value, made, tr, fresh) : value.closed;
  return {
    ...made,
    inline: value.inline.map(changes).update({ ...bounds, filter: stays, add: fresh.inline, sort: true }),
    points: value.points.map(changes).update({ ...bounds, filter: stays, add: fresh.points, sort: true }),
    whole: whole.update({ ...bounds, filter: kept, add: fresh.whole, sort: true }),
    parts: carried.update({ ...bounds, filter: stays, add: fresh.parts, sort: true }),
    closed,
    ...visibility(closed, made, value),
  };
}

/** Without anything drawn the note is as it is written. */
const screen = field<Screen>({
  create,
  update,
  empty: EMPTY,
  moved: () => EMPTY,
  provide: (own) => [
    drawnInline(own, (v) => v.inline),
    drawn(own, (v) => v.points),
    drawn(own, (v) => v.whole),
    drawn(own, (v) => v.folded),
  ],
});

/** The folds that hide something now, none of them in another one. */
export const hiddenFolds = (state: EditorState): readonly Fold[] => state.field(screen, false)?.hidden ?? [];

/** The hidden interval at a position, including its visible heading or callout title. */
export function hiddenAt(state: EditorState, pos: number): Fold | undefined {
  const hidden = hiddenFolds(state);
  const fold = hidden[firstEndingAt(hidden, pos)];
  return fold && fold.at <= pos ? fold : undefined;
}

/** What has to be unfolded for the line that begins at `at` to be seen, and to show what is under it. */
export const foldsOver = (state: EditorState, at: number): Fold[] =>
  (state.field(screen, false)?.closed ?? []).filter((fold) => fold.at === at || (fold.from < at && at <= fold.to));

export interface ClosedBlock extends Span {
  drawer: Drawer;
}
export function closedAt(state: EditorState, pos: number): ClosedBlock | null {
  let found: ClosedBlock | null = null;
  if (pos < 0 || pos > state.doc.length) return null;
  state.field(screen, false)?.whole.between(pos, pos, (from, to, value) => {
    const drawer = fixed.get(value);
    if (drawer) found = { from, to, drawer };
  });
  return found;
}

/** The block at `pos` that something else stands for now. */
export function drawnAt(state: EditorState, pos: number): Span | null {
  let found: Span | null = null;
  state.field(screen, false)?.whole.between(pos, pos, (from, to) => {
    found = { from, to };
    return false;
  });
  const at = found as Span | null;
  const fold = at && hiddenAt(state, at.from);
  return at && fold && fold.from < at.from && at.to <= fold.to ? null : at;
}

/** Whether the cursor is in the last row of its line, or the first one, up to `end`. */
export function atEdge(view: EditorView, head: number, end: number, forward: boolean): boolean {
  const is = view.coordsAtPos(head, forward ? 1 : -1);
  const edge = view.coordsAtPos(end, forward ? -1 : 1);
  return !is || !edge || (forward ? is.bottom > edge.top : is.top < edge.bottom);
}

/** Puts the cursor into the text of the drawn block at `pos`. CodeMirror goes over what something stands for. */
export function enterAt(view: EditorView, pos: number, forward: boolean): boolean {
  const { state } = view;
  const block = pos < 0 || pos > state.doc.length ? null : drawnAt(state, pos);
  if (!block) return false;
  const closed = closedAt(state, pos);
  if (closed) return closed.drawer.enter?.(view, closed.from, forward ? "above" : "below") ?? false;
  if (state.readOnly) return false;
  if (syntaxTree(state).topNode.childAfter(block.from)?.name === "Table" && state.field(held, false) !== undefined) {
    view.dispatch(enterTable(block.from, { row: forward ? 0 : Infinity, column: 0 }));
    return true;
  }
  const anchor = forward ? block.from : state.doc.lineAt(block.to).from;
  view.dispatch({ selection: { anchor }, scrollIntoView: true, userEvent: "select" });
  return true;
}
const enter = (forward: boolean) => (view: EditorView) => {
  const { doc, selection } = view.state;
  const { empty, head } = selection.main;
  if (!empty || selection.ranges.length > 1) return false;
  const line = doc.lineAt(head);
  const end = forward ? line.to : line.from;
  return atEdge(view, head, end, forward) && enterAt(view, forward ? end + 1 : end - 1, forward);
};

export const blocks: Extension = [
  placed,
  front,
  folds,
  screen,
  atoms((view) => view.state.field(screen, false)?.whole ?? RangeSet.empty),
  atoms((view) => view.state.field(screen, false)?.folded ?? RangeSet.empty),
  Prec.high(
    keys([
      { key: "ArrowDown", run: enter(true) },
      { key: "ArrowUp", run: enter(false) },
    ]),
  ),
];
