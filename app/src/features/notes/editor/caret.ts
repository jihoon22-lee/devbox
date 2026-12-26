/**
 * Where the cursor stands beside hidden marks and what the keys do there: never inside one, and no key
 * leaves one behind that has lost its text or its other half.
 */
import {
  cursorDocStart,
  cursorLineDown,
  cursorLineUp,
  cursorPageDown,
  cursorPageUp,
  deleteCharBackward,
  deleteCharForward,
  deleteGroupBackward,
  deleteGroupForward,
  selectDocStart,
  selectLineDown,
  selectLineUp,
  selectPageDown,
  selectPageUp,
} from "@codemirror/commands";
import { deleteMarkupBackward, insertNewlineContinueMarkupCommand } from "@codemirror/lang-markdown";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import {
  EditorSelection,
  type EditorState,
  type Extension,
  Prec,
  type SelectionRange,
  Text,
  type Transaction,
} from "@codemirror/state";
import type { Command, DecorationSet, EditorView } from "@codemirror/view";
import { calloutOn } from "../markdown/callouts";
import { frontEnd } from "../markdown/front";
import { closedAt } from "./blocks";
import { front } from "./front";
import { filter, handlers, keys } from "./guard";
import { drawing, leads } from "./marks";
import { placed } from "./touch";

export { start } from "./touch";

interface Hidden {
  from: number;
  to: number;
  /** In front of the text of its line. */
  lead: boolean;
}

/** Where the text of the line at `pos` begins: behind the marks the line starts with. */
export function textStart(state: EditorState, pos: number): number {
  let at = state.doc.lineAt(pos).from;
  for (const { from, to } of leads(state, pos)) if (from <= at) at = Math.max(at, to);
  return at;
}

/**
 * Where a cursor that came to `pos` stands. `hidden` is what was hidden on the line before it came: marks
 * between `pos` and the end or the start of the text that the user did not see.
 */
export function outside(state: EditorState, hidden: readonly Hidden[], pos: number): number {
  const line = state.doc.lineAt(pos);
  const first = textStart(state, pos);
  if (hidden.some(({ from, to, lead }) => lead && from <= pos && pos < to)) return first;
  const inOrder = [...hidden].sort((a, b) => a.from - b.from);
  let end = pos;
  for (const { from, to } of inOrder) if (from >= pos && from <= end) end = Math.max(end, to);
  if (end === line.to) return end;
  let begin = pos;
  for (const { from, to, lead } of inOrder.reverse())
    if (!lead && to <= pos && to >= begin) begin = Math.min(begin, from);
  return begin <= first && pos > first ? first : pos;
}

/** What is hidden on the line of `pos` in `drawn`. */
function hiddenAt(state: EditorState, drawn: DecorationSet, pos: number): Hidden[] {
  const { from, to } = state.doc.lineAt(pos);
  const found: Hidden[] = [];
  drawn.between(from, to, (from, to, { spec }) => {
    if (spec.hidden) found.push({ from, to, lead: !!spec.lead });
  });
  return found;
}
const drawnNow = (view: EditorView) => view.plugin(drawing)?.decorations;

/** In code or in the front matter, where a letter is only a letter. */
export function inCode(state: EditorState, pos: number): boolean {
  if (pos < (state.field(front, false) ?? frontEnd(state.doc))) return true;
  const { to } = state.doc.lineAt(pos);
  const tree = ensureSyntaxTree(state, to, 50) ?? syntaxTree(state);
  for (let node = tree.resolveInner(pos, -1); node.parent; node = node.parent)
    if (node.name === "FencedCode" || node.name === "CodeBlock") return true;
  return false;
}

const moved = (range: SelectionRange, head: number, extend: boolean) =>
  extend
    ? EditorSelection.range(range.anchor, head, range.goalColumn)
    : EditorSelection.cursor(head, range.assoc, range.bidiLevel ?? undefined, range.goalColumn);

/** Runs a command of CodeMirror's, then puts each cursor where it may stand. */
export const settled =
  (command: Command, extend: boolean): Command =>
  (view) => {
    const drawn = drawnNow(view);
    if (!command(view)) return false;
    const { state } = view;
    if (!drawn) return true;
    const ranges = state.selection.ranges.map((range) => {
      const { head, anchor } = range;
      const first = textStart(state, head);
      const line = state.doc.lineAt(head).from;
      // From the start of a line to that of another one: whole lines are selected.
      const whole = extend && anchor === state.doc.lineAt(anchor).from;
      const to =
        head <= first && whole ? line : head < first ? first : outside(state, hiddenAt(state, drawn, head), head);
      return to === head ? range : moved(range, to, extend);
    });
    const selection = EditorSelection.create(ranges, state.selection.mainIndex);
    if (!selection.eq(state.selection)) view.dispatch({ selection, scrollIntoView: true, userEvent: "select" });
    return true;
  };

/** To the start of the text; from there to the start of the line. In a further row to the start of the row. */
const home =
  (extend: boolean): Command =>
  (view) => {
    const { state } = view;
    const drawn = drawnNow(view);
    if (!drawn || state.selection.ranges.some(({ head }) => inCode(state, head))) return false;
    const ranges = state.selection.ranges.map((range) => {
      const { head } = range;
      const first = textStart(state, head);
      const row = view.moveToLineBoundary(range, false).head;
      const top = row <= first || outside(state, hiddenAt(state, drawn, head), row) === first;
      const to = !top ? row : head > first ? first : state.doc.lineAt(head).from;
      return extend ? EditorSelection.range(range.anchor, to) : EditorSelection.cursor(to, 1);
    });
    const selection = EditorSelection.create(ranges, state.selection.mainIndex);
    view.dispatch({ selection, scrollIntoView: true, userEvent: "select" });
    return true;
  };

const end =
  (extend: boolean): Command =>
  (view) => {
    const { state } = view;
    const drawn = drawnNow(view);
    if (!drawn) return false;
    const ranges = state.selection.ranges.map((range) => {
      const row = view.moveToLineBoundary(range, true).head;
      const to = Math.max(row, outside(state, hiddenAt(state, drawn, range.head), row));
      return extend ? EditorSelection.range(range.anchor, to) : EditorSelection.cursor(to, -1);
    });
    const selection = EditorSelection.create(ranges, state.selection.mainIndex);
    view.dispatch({ selection, scrollIntoView: true, userEvent: "select" });
    return true;
  };

/** The one cursor of a note that can be written; undefined with a selection. */
function cursor({ readOnly, selection }: EditorState): number | undefined {
  return readOnly || selection.ranges.length > 1 || !selection.main.empty ? undefined : selection.main.head;
}

const QUOTE = /^[ \t]*(?:>[ \t]*)*/;
/** Quotes, then list marks, then perhaps a box: the start of an item's first line. The rest is a heading's. */
const ITEM = /^([ \t]*(?:>[ \t]*)*(?:(?:[-*+]|\d{1,9}[.)])[ \t]+)+)(\[[ xX]\][ \t]+)?(.*)$/;
/** Goes on with a list or a quote. On an empty item it ends the list, also one with blank lines between its items. */
export const continueList = insertNewlineContinueMarkupCommand({ nonTightLists: false });

/** Enter where the text begins: the text goes down with its marks, and what stays above is empty. */
const enter: Command = (view) => {
  const { state } = view;
  const at = cursor(state);
  if (at === undefined) return false;
  const line = state.doc.lineAt(at);
  if (at === line.from || at === line.to || at !== textStart(state, at)) return false;
  const marks = state.sliceDoc(line.from, at);
  const [, above, box = "", rest = ""] = ITEM.exec(marks) ?? [];
  if (above === undefined) {
    const quote = QUOTE.exec(marks)?.[0] ?? "";
    // The `#` of a heading and the `[!말]` of a callout go down with it. A quote goes on as anywhere in its text.
    if (quote === marks) return false;
    view.dispatch({
      changes: { from: line.from + quote.length, insert: state.lineBreak + quote },
      userEvent: "input",
      scrollIntoView: true,
    });
    return true;
  }
  // CodeMirror counts the numbers on. What it leaves out goes in: the blank behind the mark that stays
  // above, a box there, and the item's own box and `#` below.
  let made: Transaction | undefined;
  if (!continueList({ state, dispatch: (tr) => (made = tr) }) || !made) return false;
  const { newDoc, newSelection } = made as Transaction;
  const { head } = newSelection.main;
  const lower = newDoc.lineAt(head);
  // An empty item can lose a marker or an indentation level without splitting its line.
  if (lower.number <= line.number) {
    view.dispatch(made);
    return true;
  }
  // In a loose list the continuation leaves a blank line between the two items.
  const upper = newDoc.line(line.number);
  const below = newDoc.sliceString(lower.from, head).replace(/\[[ xX]\][ \t]+$/, "");
  const put = (made as Transaction).state.changes([
    { from: upper.from, to: upper.to, insert: above + (box && "[ ] ") },
    { from: lower.from, to: head, insert: below + box + rest },
  ]);
  view.dispatch({
    changes: (made as Transaction).changes.compose(put),
    selection: { anchor: put.mapPos(head, 1) },
    userEvent: "input",
    scrollIntoView: true,
  });
  return true;
};

const HEAD = /(?:\[[ xX]\]|#{1,6}|\[![^[\]\s]{1,40}\][+-]?)[ \t]+$/u;
/** A callout without a title has no blank behind its mark. */
const WORD = /\[![^[\]\s]{1,40}\][+-]?$/u;

/** Backspace where the text begins takes the `#`s, the box or the `[!말]` away as a whole. */
const backspace: Command = (view) => {
  const { state } = view;
  const at = cursor(state);
  if (at === undefined || at !== textStart(state, at)) return false;
  const marks = state.sliceDoc(state.doc.lineAt(at).from, at);
  // One that is seen is deleted letter by letter, as any text.
  const mark = HEAD.exec(marks) ?? (state.field(placed, false) === false ? WORD.exec(marks) : null);
  if (!mark) return false;
  view.dispatch({ changes: { from: at - mark[0].length, to: at }, userEvent: "delete.backward", scrollIntoView: true });
  return true;
};

/** Delete at the end of a line brings the text of the next one up, without the marks in front of it. */
const remove: Command = (view) => {
  const { state } = view;
  const at = cursor(state);
  if (at === undefined) return false;
  const line = state.doc.lineAt(at);
  // To an empty line the next one comes up as it is.
  if (at !== line.to || at === state.doc.length || !line.text.trim()) return false;
  const to = textStart(state, at + 1);
  if (to === at + 1) return false;
  view.dispatch({ changes: { from: at, to }, userEvent: "delete.forward", scrollIntoView: true });
  return true;
};

/** Deletes as `command` does, but only up to a mark that was hidden. Right in front of one it shows the mark. */
const upToMarks =
  (command: Command): Command =>
  (view) => {
    const { state } = view;
    const drawn = drawnNow(view);
    const at = cursor(state);
    const made: Transaction[] = [];
    // Keeps what it is given. Still a view, because CodeMirror asks one for the ranges that go as a whole.
    const asked: EditorView = Object.create(view, { dispatch: { value: (tr: Transaction) => made.push(tr) } });
    if (!drawn || at === undefined || !command(asked)) return false;
    // Beside folded text the deletion has become one that shows it: `foldRules.ts`.
    const shows = made.find(({ docChanged }) => !docChanged);
    if (shows) {
      view.dispatch(shows);
      return true;
    }
    let [from, to] = [at, at];
    for (const { changes } of made) changes.iterChangedRanges((first, last) => ([from, to] = [first, last]));
    const [first, last] = [from, to];
    drawn.between(first, last, (begin, end, { spec }) => {
      if (!spec.hidden || end <= first || begin >= last) return;
      if (end <= at) from = Math.max(from, end);
      else if (begin >= at) to = Math.min(to, begin);
    });
    if (from === to) view.dispatch({ selection: { anchor: at }, userEvent: "select" });
    else
      view.dispatch({
        changes: { from, to },
        userEvent: `delete.${from < at ? "back" : "for"}ward`,
        scrollIntoView: true,
      });
    return true;
  };

/** Where the text begins, every key that deletes backward does what Backspace does there. */
const backward =
  (command: Command): Command =>
  (view) => {
    const { state } = view;
    const at = cursor(state);
    if (at === undefined) return false;
    if (backspace(view)) return true;
    if (at > state.doc.lineAt(at).from && at === textStart(state, at))
      return deleteMarkupBackward(view) || deleteCharBackward(view);
    return upToMarks(command)(view);
  };
const forward =
  (command: Command): Command =>
  (view) =>
    remove(view) || upToMarks(command)(view);

/** Text goes on at the first character of these. Before any other block it would become a part of it. */
const GOES_ON = /^(Paragraph|ATXHeading\d|SetextHeading\d|BulletList|OrderedList|Blockquote)$/;

/** What the first letter of a note just opened needs around it, when it cannot go in where the cursor is. */
function room(state: EditorState, composing = false): { before: string; after: string } | null {
  const at = cursor(state);
  if (at === undefined) return null;
  if (at === 0 || composing) {
    const closed = closedAt(state, at);
    if (closed?.from === at) return { before: "", after: "\n\n" };
    if (closed?.to === at) return { before: at === state.field(front, false) ? "\n" : "\n\n", after: "" };
  }
  if (state.field(placed, false) !== false) return null;
  const line = state.doc.lineAt(at);
  // The note ends with the front matter's own last line.
  if (at > line.from && at === state.field(front, false)) return { before: "\n", after: "" };
  // Right behind a `[!말]` there has to be a blank.
  const callout = at === line.to ? calloutOn(line.text) : null;
  if (callout && line.from + callout.to === at && !/[ \t]$/.test(line.text)) return { before: " ", after: "" };
  if (at !== line.from || !line.text.trim()) return null;
  const tree = ensureSyntaxTree(state, line.to, 50) ?? syntaxTree(state);
  const block = tree.topNode.childAfter(at);
  if (!block || block.from > line.to) return null;
  const only = block.firstChild;
  const picture =
    block.name === "Paragraph" && only?.name === "Image" && only.from === block.from && only.to === line.to;
  return picture || !GOES_ON.test(block.name) ? { before: "", after: "\n\n" } : null;
}

/** The keys that write. An input method that is switched on or off sends 229 as well, with another code. */
const WRITES =
  /^(?:Key[A-Z]|Digit\d|Numpad\w+|Minus|Equal|Bracket(?:Left|Right)|Backslash|Semicolon|Quote|Backquote|Comma|Period|Slash|Intl\w+)$/;

/** Makes the room, right before the letter. Once an input method has begun, nothing may change around it. */
function makeRoom(view: EditorView, composing = false): void {
  const gap = room(view.state, composing);
  if (!gap) return;
  const at = view.state.selection.main.head;
  view.dispatch({
    changes: { from: at, insert: gap.before + gap.after },
    selection: { anchor: at + gap.before.length },
    userEvent: "input.type",
  });
}

export const caret: Extension = [
  placed,
  front,
  Prec.high(
    keys([
      { key: "Home", run: home(false), shift: home(true) },
      { key: "End", run: end(false), shift: end(true) },
      { key: "ArrowUp", run: settled(cursorLineUp, false), shift: settled(selectLineUp, true) },
      { key: "ArrowDown", run: settled(cursorLineDown, false), shift: settled(selectLineDown, true) },
      { key: "PageUp", run: settled(cursorPageUp, false), shift: settled(selectPageUp, true) },
      { key: "PageDown", run: settled(cursorPageDown, false), shift: settled(selectPageDown, true) },
      { key: "Mod-Home", run: settled(cursorDocStart, false), shift: settled(selectDocStart, true) },
      { key: "Enter", run: enter },
      { key: "Backspace", run: backspace, shift: backward(deleteCharBackward) },
      { key: "Mod-Backspace", run: backward(deleteGroupBackward) },
      // With Shift it is the browser's key to cut, which takes the whole line.
      { key: "Delete", run: forward(deleteCharForward) },
      { key: "Mod-Delete", run: forward(deleteGroupForward) },
    ]),
  ),
  // Pictures and table cells already have a destination, independent of the outer cursor.
  filter((tr) => {
    const pasted =
      tr.docChanged &&
      tr.isUserEvent("input.paste") &&
      !tr.isUserEvent("input.paste.picture") &&
      !tr.isUserEvent("input.paste.cell");
    const gap = pasted ? room(tr.startState) : null;
    if (!gap) return tr;
    // At the cursor, also when CodeMirror puts it at the start of the line: that is where a line copied whole goes.
    const at = tr.startState.selection.main.head;
    let text = Text.empty;
    tr.changes.iterChanges((_from, _to, _start, _end, inserted) => {
      text = inserted;
    });
    return {
      changes: { from: at, insert: gap.before + text + gap.after },
      selection: { anchor: at + gap.before.length + text.length },
      userEvent: "input.paste",
      scrollIntoView: true,
    };
  }),
  handlers({
    keydown(event, view) {
      const { keyCode, code, isComposing, ctrlKey, altKey, metaKey } = event;
      if (keyCode === 229 && !isComposing && !ctrlKey && !altKey && !metaKey && WRITES.test(code)) makeRoom(view, true);
    },
    beforeinput(event, view) {
      if (event.inputType === "insertText" && !event.isComposing) makeRoom(view);
    },
    mousedown(event, view) {
      const { button, detail, shiftKey, ctrlKey, altKey, metaKey } = event;
      if (button !== 0) return;
      const plain = detail === 1 && !shiftKey && !ctrlKey && !altKey && !metaKey;
      view.plugin(drawing)?.hold((drawn) => {
        const { state } = view;
        const { main, ranges } = state.selection;
        if (!plain || !main.empty || ranges.length > 1) return undefined;
        const anchor = outside(state, hiddenAt(state, drawn, main.head), main.head);
        return anchor === main.head ? undefined : { anchor };
      });
    },
  }),
];
