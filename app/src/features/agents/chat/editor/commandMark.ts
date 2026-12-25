import { invertedEffects } from "@codemirror/commands";
import {
  type EditorState,
  type Extension,
  Facet,
  StateEffect,
  StateField,
  type Transaction,
  type TransactionSpec,
} from "@codemirror/state";
import { Decoration, EditorView } from "@codemirror/view";
import { firstWord, type Mark, sameMark } from "../../detail/drafts";

/** The names a mark can be put on. Empty until the tool told of its commands. */
export const commandNames = Facet.define<readonly string[], readonly string[]>({ combine: (lists) => lists[0] ?? [] });
/** Sets the mark as it is: of the store, of a pick, or of [글로 바꾸기]. */
export const setMark = StateEffect.define<Mark>();

const TYPED: Mark = { origin: "typed" };
const OUTSIDE: Mark = { origin: "outside" };
const PUT_IN = ["input.paste", "input.drop", "move.drop"];

/** The first word with its stroke, or the whole name it is `marked` with. "" if the text starts with something else. */
function wordOf(state: EditorState, marked?: string): string {
  const { text } = state.doc.line(1);
  return text.startsWith("/") ? firstWord(text, marked) : "";
}

/** Whether a paste or a drop had a part in the first word, which was `before`. */
function putInto(tr: Transaction, word: string, before: string): boolean {
  if (!PUT_IN.some((event) => tr.isUserEvent(event))) return false;
  let into = word !== before;
  tr.changes.iterChangedRanges((_fromA, _toA, from, to) => {
    if (from < to && from < word.length) into = true;
  });
  return into;
}

function markAfter(mark: Mark, tr: Transaction): Mark {
  // Undo and redo bring theirs this way too. Of steps undone at once the oldest comes last.
  const given = tr.effects.findLast((effect) => effect.is(setMark));
  if (given) return given.value;
  const names = tr.state.facet(commandNames);
  if (!tr.docChanged && names === tr.startState.facet(commandNames)) return mark;
  const word = wordOf(tr.state, mark.name);
  if (!word) return TYPED;
  if (putInto(tr, word, wordOf(tr.startState, mark.name))) return OUTSIDE;
  const name = word.slice(1);
  const { origin } = mark;
  // Who writes on with a mark that a list gave has seen it.
  if (mark.name === name) return tr.docChanged ? { name, origin } : mark;
  // Whatever is behind the first word starts with a space or a line break.
  const ended = tr.state.doc.length > word.length;
  if (origin !== "typed" || !ended || !names.includes(name)) return { origin };
  return tr.docChanged ? { name, origin } : { name, origin, late: true };
}

const command = Decoration.mark({ class: "cm-command" });

/** What is known of the first word: the command it is marked as, and whether the user typed it here. */
export const commandMark = StateField.define<Mark>({
  create: () => TYPED,
  update(mark, tr) {
    const next = markAfter(mark, tr);
    return sameMark(mark, next) ? mark : next;
  },
  provide: (field) =>
    EditorView.decorations.from(field, ({ name }) =>
      name === undefined ? Decoration.none : Decoration.set(command.range(0, name.length + 1)),
    ),
});

export const commandMarks = (mark: Mark): Extension => [
  commandMark.init(() => mark),
  invertedEffects.of((tr) =>
    tr.docChanged || tr.effects.some((effect) => effect.is(setMark))
      ? [setMark.of(tr.startState.field(commandMark))]
      : [],
  ),
];

/** Of a name with nothing behind it, which gets its mark only as it is sent. */
export function markWhole(state: EditorState): TransactionSpec | undefined {
  const { name, origin } = state.field(commandMark);
  const word = wordOf(state);
  const whole = word.length > 0 && word.length === state.doc.length;
  if (name !== undefined || origin !== "typed" || !whole) return undefined;
  const sent = word.slice(1);
  if (!state.facet(commandNames).includes(sent)) return undefined;
  return { effects: setMark.of({ name: sent, origin, late: true }) };
}
