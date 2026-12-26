import { history, historyKeymap, insertNewline, isolateHistory, standardKeymap } from "@codemirror/commands";
import { Annotation, Compartment, type EditorState, type Extension, type TransactionSpec } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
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
import { unseenMarks } from "./unseenMarks";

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

/** As the app's text boxes look: one line to ten, then it scrolls. In a low pane three (`Chat.module.css`). */
const look = EditorView.theme({
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "inherit", lineHeight: "20px", maxHeight: "212px", overflowY: "auto" },
  // Not as wide as the line of an empty box would like to be.
  // The enclosing editor already has a focus outline.
  ".cm-content": { boxShadow: "none", outline: "none", minWidth: "0", padding: "6px 0", caretColor: "var(--fg)" },
  ".cm-line": { padding: "0 var(--space-2)" },
  // One line: an empty box is no higher for it. All of it is in `aria-placeholder`.
  ".cm-placeholder": {
    maxWidth: "100%",
    overflow: "hidden",
    color: "var(--fg-muted)",
    textOverflow: "ellipsis",
    whiteSpace: "nowrap",
  },
  ".cm-command": { color: "var(--accent)", textDecoration: "underline" },
  "@media (forced-colors: active)": {
    // No Canvas backplate, which would hide HighlightText (`CommandPalette.module.css`).
    ".cm-command": { forcedColorAdjust: "none", backgroundColor: "Highlight", color: "HighlightText" },
  },
  // Over the red of CodeMirror's own theme.
  ".cm-line .cm-specialChar": { color: "var(--warn)" },
  ".cm-path": { backgroundColor: "var(--selection)", borderRadius: "var(--radius-sm)" },
});

/** `changed` is told when the text or the mark is another one, but not of what was read from the store. */
export const editorExtensions = ({ command: name, origin, late }: Draft, changed: () => void): Extension => [
  commandMarks({ name, origin, late }),
  pathMarks,
  unseenMarks,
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
