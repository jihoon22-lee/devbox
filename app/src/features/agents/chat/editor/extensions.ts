import { history, historyKeymap, insertNewline, isolateHistory, standardKeymap } from "@codemirror/commands";
import { Annotation, Compartment, type EditorState, type Extension, type TransactionSpec } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  highlightSpecialChars,
  keymap,
  MatchDecorator,
  placeholder,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import { type Draft, sameMark } from "../../detail/drafts";
import type { SuggestSource } from "../suggest";
import { commandMark, commandMarks, commandNames, setMark } from "./commandMark";
import { suggestSources } from "./suggestList";

/** A change that was read from the store: it is not written there again. */
export const fromDraft = Annotation.define<boolean>();

const changing = new Compartment();
/** Puts in what may change while the editor is open. */
export const newSettings = (
  text: string,
  commands: readonly string[],
  suggest: readonly SuggestSource[],
): TransactionSpec => ({
  effects: changing.reconfigure([placeholder(text), commandNames.of(commands), suggestSources.of(suggest)]),
});

// `@src/main.rs` and `@"docs/my notes.md"`, but not the address `a@b.com`. They go out letter by letter.
const paths = new MatchDecorator({
  regexp: /(?<=^|[\s([{])@(?:"[^"\n]+"|[^\s"]+)/g,
  decoration: Decoration.mark({ class: "cm-path" }),
});
const pathMarks = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = paths.createDeco(view);
    }
    update(update: ViewUpdate) {
      this.decorations = paths.updateDeco(update, this.decorations);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

/**
 * A character that is not seen, or that changes the order of what is seen, is shown by its number. The text
 * stays as it is.
 */
const unseen = highlightSpecialChars({
  // The bidirectional controls that the list of CodeMirror leaves out.
  addSpecialChars: /[\u202a-\u202c\u2068]/g,
  render(code) {
    const mark = document.createElement("span");
    mark.className = "cm-specialChar";
    mark.textContent = `\\u{${code.toString(16)}}`;
    mark.setAttribute("aria-label", `보이지 않는 문자 ${mark.textContent}`);
    return mark;
  },
});

/** As the app's text boxes look: one line to ten, then it scrolls. */
const look = EditorView.theme({
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "inherit", lineHeight: "20px", maxHeight: "212px", overflowY: "auto" },
  ".cm-content": { padding: "6px 0", caretColor: "var(--fg)" },
  ".cm-line": { padding: "0 var(--space-2)" },
  ".cm-placeholder": { color: "var(--fg-muted)" },
  ".cm-command": { color: "var(--accent)" },
  // Over the red of CodeMirror's own theme.
  ".cm-line .cm-specialChar": { color: "var(--warn)" },
  ".cm-path": { backgroundColor: "var(--selection)", borderRadius: "var(--radius-sm)" },
});

/** `changed` is told when the text or the mark is another one, but not of what was read from the store. */
export const editorExtensions = ({ command: name, origin, late }: Draft, changed: () => void): Extension => [
  commandMarks({ name, origin, late }),
  pathMarks,
  unseen,
  history(),
  EditorView.lineWrapping,
  look,
  changing.of([]),
  EditorView.contentAttributes.of({ "aria-label": "에이전트에게 보낼 지시" }),
  // CodeMirror would type in what a dropped file holds.
  EditorView.domEventHandlers({ drop: (event) => !!event.dataTransfer?.files.length }),
  EditorView.updateListener.of((update) => {
    if (update.transactions.some((tr) => tr.annotation(fromDraft))) return;
    if (update.docChanged || update.startState.field(commandMark) !== update.state.field(commandMark)) changed();
  }),
  // Not `defaultKeymap`: it moves and deletes lines with keys of the app, and breaks the line at Ctrl+Enter.
  keymap.of([{ key: "Enter", run: insertNewline, shift: insertNewline }, ...historyKeymap, ...standardKeymap]),
];

/** Makes the editor hold `draft`: only the part that differs is changed. */
export function taken(state: EditorState, draft: Draft, cursorToEnd: boolean): TransactionSpec | undefined {
  const { text, command: name, origin, late } = draft;
  const held = state.doc.toString();
  const mark = { name, origin, late };
  if (held === text && sameMark(state.field(commandMark), mark)) return undefined;
  const most = Math.min(held.length, text.length);
  let from = 0;
  while (from < most && held.charCodeAt(from) === text.charCodeAt(from)) from++;
  let behind = 0;
  while (
    behind < most - from &&
    held.charCodeAt(held.length - 1 - behind) === text.charCodeAt(text.length - 1 - behind)
  )
    behind++;
  return {
    changes: { from, to: held.length - behind, insert: text.slice(from, text.length - behind) },
    ...(cursorToEnd && held !== text && { selection: { anchor: text.length }, scrollIntoView: true }),
    effects: setMark.of(mark),
    // A step of its own to undo, whatever was typed just before.
    annotations: [fromDraft.of(true), isolateHistory.of("full")],
  };
}
