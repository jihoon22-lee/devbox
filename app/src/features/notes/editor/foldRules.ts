/** The button and the keys that fold, and what the cursor and a deletion do beside the text that is hidden. */
import { syntaxTree } from "@codemirror/language";
import {
  EditorSelection,
  type EditorState,
  type Extension,
  Prec,
  type Range,
  type SelectionRange,
  type Transaction,
} from "@codemirror/state";
import { type Command, Decoration, type DecorationSet, type EditorView } from "@codemirror/view";
import { whenQuiet } from "../../documents/composition";
import { atEdge, enterAt, hiddenFolds } from "./blocks";
import { settled } from "./caret";
import { canFold, type Fold, foldAround, foldAt, folding, folds, setFold } from "./folds";
import { filter, keys, on, plugin, SafeWidget } from "./guard";
import { asked, renewed } from "./marks";

const SVG = "http://www.w3.org/2000/svg";
function chevron(): SVGElement {
  const svg = document.createElementNS(SVG, "svg");
  const path = document.createElementNS(SVG, "path");
  svg.setAttribute("viewBox", "0 0 24 24");
  path.setAttribute("d", "m9 18 6-6-6-6");
  path.setAttribute("fill", "none");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", "2");
  path.setAttribute("stroke-linecap", "round");
  path.setAttribute("stroke-linejoin", "round");
  svg.append(path);
  return svg;
}

/** Folds or unfolds, once nothing is composed. A cursor that has to leave what is folded is scrolled to. */
function toggle(view: EditorView, line: number, closed: boolean) {
  whenQuiet(view, () => {
    const { state } = view;
    const fold = line <= state.doc.lines ? foldAt(state, state.doc.line(line).from) : null;
    if (!fold) return;
    const spec = folding(state, fold, closed);
    view.dispatch({ ...spec, scrollIntoView: !!spec.selection });
  });
}

const listeners = new WeakMap<HTMLElement, (() => void)[]>();

class FoldButton extends SafeWidget {
  constructor(private readonly hides: boolean) {
    super();
  }
  draw(view: EditorView) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "cm-note-fold";
    // The keyboard folds with its own keys.
    button.tabIndex = -1;
    button.append(chevron());
    this.redraw(button);
    listeners.set(button, [
      // The selection and the focus stay where they are.
      on(view, button, "mousedown", (event) => event.preventDefault()),
      on(view, button, "click", () => {
        const line = view.state.doc.lineAt(view.posAtDOM(button)).number;
        toggle(view, line, button.ariaExpanded === "true");
      }),
    ]);
    return button;
  }
  override redraw(button: HTMLElement) {
    button.setAttribute("aria-expanded", String(!this.hides));
    button.setAttribute("aria-label", this.hides ? "펴기" : "접기");
    button.title = this.hides ? "펴기" : "접기";
    return true;
  }
  same(other: this) {
    return other.hides === this.hides;
  }
  override gone(button: HTMLElement) {
    for (const off of listeners.get(button) ?? []) off();
  }
}
const button = (hides: boolean) => Decoration.widget({ widget: new FoldButton(hides), side: 1 });
const [folded, unfolded] = [button(true), button(false)];

function buttonsIn(view: EditorView): Range<Decoration>[] {
  const { state } = view;
  const { doc } = state;
  const hidden = new Set(hiddenFolds(state).map(({ at }) => at));
  const top = syntaxTree(state).topNode;
  const found = new Map<number, Range<Decoration>>();
  for (const { from, to } of view.visibleRanges)
    for (let node = top.childAfter(from); node && node.from <= to; node = node.nextSibling) {
      if (!canFold(node)) continue;
      const line = doc.lineAt(node.from);
      found.set(line.from, (hidden.has(line.from) ? folded : unfolded).range(line.to));
    }
  return [...found.values()];
}

const buttons = plugin(
  (view) => {
    let decorations: DecorationSet = Decoration.set(buttonsIn(view), true);
    return {
      get decorations() {
        return decorations;
      },
      update(update) {
        const { docChanged, viewportChanged, startState, state } = update;
        const other = syntaxTree(startState) !== syntaxTree(state) || hiddenFolds(startState) !== hiddenFolds(state);
        if (docChanged || viewportChanged || other || asked(update))
          decorations = renewed(decorations, update, () => buttonsIn(view));
      },
    };
  },
  { decorations: (value) => value.decorations },
);

/** What is hidden behind the line that `pos` is on, up to where the line is seen to end. */
const behind = (state: EditorState, pos: number) => hiddenFolds(state).find(({ at, from }) => at <= pos && pos <= from);
/** What is hidden right above the line that `pos` is on. */
const above = (state: EditorState, pos: number) => {
  const { from } = state.doc.lineAt(pos);
  return hiddenFolds(state).find(({ to }) => to === from - 1);
};

const cursor = EditorSelection.cursor;
/** Moves the head of the selection, or the one cursor, to where `to` says. False when it says nothing. */
const going =
  (to: (view: EditorView, main: SelectionRange) => SelectionRange | undefined, extend: boolean): Command =>
  (view) => {
    const { main, ranges } = view.state.selection;
    if (ranges.length > 1 || (!extend && !main.empty)) return false;
    const next = to(view, main);
    if (!next) return false;
    const range = extend ? EditorSelection.range(main.anchor, next.head, next.goalColumn) : next;
    // Of a range by itself only the ends are taken, and the column is lost.
    view.dispatch({ selection: EditorSelection.create([range]), scrollIntoView: true, userEvent: "select" });
    return true;
  };

/** How far right of the text's left edge the cursor is, which up and down keep. */
function columnAt(view: EditorView, { head, assoc, goalColumn }: SelectionRange): number | undefined {
  if (goalColumn !== undefined) return goalColumn;
  const left = view.coordsAtPos(head, assoc || 1)?.left;
  return left === undefined ? undefined : left - view.contentDOM.getBoundingClientRect().left;
}

/** Down from a line with hidden text: measured from the end of that text. */
const down = (extend: boolean): Command => {
  const step = settled(
    going((view, main) => {
      const fold = behind(view.state, main.head);
      if (!fold) return undefined;
      const from = cursor(fold.to, -1, undefined, columnAt(view, main));
      const next = view.moveVertically(from, true);
      return next.head > fold.to ? next : cursor(fold.to + 1, 1, undefined, from.goalColumn);
    }, extend),
    extend,
  );
  return (view) => {
    const { doc, selection } = view.state;
    const { main, ranges } = selection;
    const fold = ranges.length > 1 || (!extend && !main.empty) ? undefined : behind(view.state, main.head);
    if (!fold || !atEdge(view, main.head, fold.from, true)) return false;
    if (fold.to === doc.length) return true;
    return (!extend && enterAt(view, fold.to + 1, true)) || step(view);
  };
};

/** Up to a line with hidden text, no further than it is seen. */
const up = (extend: boolean) =>
  settled(
    going((view, main) => {
      const fold = above(view.state, main.head);
      if (!fold || !atEdge(view, main.head, view.state.doc.lineAt(main.head).from, false)) return undefined;
      const goal = columnAt(view, main);
      const { head } = view.moveVertically(cursor(main.head, 1, undefined, goal), false);
      return cursor(Math.max(fold.at, Math.min(head, fold.from)), -1, undefined, goal);
    }, extend),
    extend,
  );

const end = (extend: boolean) =>
  going((view, { head }) => {
    const fold = behind(view.state, head);
    return fold && atEdge(view, head, fold.from, true) ? cursor(fold.from, -1) : undefined;
  }, extend);

/** Over the hidden text to the start of the next line, and back to where the line is seen to end. */
const right = (extend: boolean) =>
  going(({ state }, { head }) => {
    const fold = behind(state, head);
    if (!fold || head !== fold.from) return undefined;
    return fold.to === state.doc.length ? cursor(head, -1) : cursor(fold.to + 1, 1);
  }, extend);
const left = (extend: boolean) =>
  going(({ state }, { head }) => {
    const fold = above(state, head);
    return fold && head === fold.to + 1 ? cursor(fold.from, -1) : undefined;
  }, extend);

const fold =
  (find: (state: EditorState, pos: number) => Fold | null, closed: boolean): Command =>
  (view) => {
    const { state } = view;
    const found = find(state, state.selection.main.head);
    if (found) toggle(view, state.doc.lineAt(found.at).number, closed);
    return true;
  };

/** A deletion that comes to hidden text shows it instead. One of what is selected goes on. */
function deleting(tr: Transaction, hidden: readonly Fold[]) {
  const alone = tr.startState.selection.ranges.every(({ empty }) => empty);
  if (!alone || !tr.isUserEvent("delete") || tr.isUserEvent("delete.block")) return tr;
  const met = new Set<Fold>();
  tr.changes.iterChangedRanges((from, to) => {
    for (const fold of hidden) if (to > fold.from && from <= fold.to) met.add(fold);
  });
  return met.size ? { effects: [...met].map(({ at }) => setFold.of({ at, closed: false })) } : tr;
}

/** No cursor stands at the end of hidden text: what is typed there would not be seen. */
function seen(range: SelectionRange, hidden: readonly Fold[], pointer: boolean): SelectionRange {
  const { from, to, empty, head } = range;
  for (const fold of hidden) {
    if (empty && head === fold.to) return EditorSelection.cursor(fold.from, -1);
    // Three clicks select the line with its end, which is that of the hidden text.
    if (!pointer || empty || (to !== fold.to && !(from === fold.at && to === fold.to + 1))) continue;
    if (from >= fold.from) return EditorSelection.cursor(fold.from, -1);
    return head === to ? EditorSelection.range(from, fold.from) : EditorSelection.range(fold.from, from);
  }
  return range;
}

const beside = filter((tr) => {
  const hidden = hiddenFolds(tr.startState);
  if (!hidden.length || tr.effects.some((effect) => effect.is(setFold))) return tr;
  if (tr.docChanged) return deleting(tr, hidden);
  if (!tr.selection) return tr;
  const pointer = tr.isUserEvent("select.pointer");
  const { ranges, mainIndex } = tr.selection;
  const selection = EditorSelection.create(
    ranges.map((range) => seen(range, hidden, pointer)),
    mainIndex,
  );
  return selection.eq(tr.selection) ? tr : [tr, { selection }];
});

const both = (key: string, of: (extend: boolean) => Command) => ({ key, run: of(false), shift: of(true) });

export const foldRules: Extension = [
  folds,
  buttons,
  Prec.high(
    keys([
      both("ArrowDown", down),
      both("ArrowUp", up),
      both("End", end),
      both("ArrowRight", right),
      both("ArrowLeft", left),
      both("Mod-ArrowRight", right),
      both("Mod-ArrowLeft", left),
      { key: "Shift-Mod-[", run: fold(foldAround, true) },
      { key: "Shift-Mod-]", run: fold(foldAt, false) },
    ]),
  ),
  // CodeMirror asks the lowest filter first.
  Prec.lowest(beside),
];
