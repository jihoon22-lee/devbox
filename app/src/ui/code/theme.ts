import { HighlightStyle, syntaxHighlighting, type TagStyle } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView, tooltips } from "@codemirror/view";
import { type Tag, tags } from "@lezer/highlight";

type TokenColor = { name: string; tag: Tag | readonly Tag[]; style: Record<string, string> };
const CODE: readonly TokenColor[] = [
  { name: "comment", tag: tags.comment, style: { color: "var(--fg-muted)", fontStyle: "italic" } },
  { name: "keyword", tag: [tags.keyword, tags.operator, tags.modifier], style: { color: "var(--term-magenta)" } },
  { name: "string", tag: [tags.string, tags.special(tags.string), tags.regexp], style: { color: "var(--term-green)" } },
  { name: "number", tag: [tags.number, tags.bool, tags.null, tags.atom], style: { color: "var(--term-yellow)" } },
  {
    name: "function",
    tag: [tags.function(tags.variableName), tags.function(tags.propertyName)],
    style: { color: "var(--term-blue)" },
  },
  { name: "type", tag: [tags.typeName, tags.className, tags.namespace], style: { color: "var(--term-yellow)" } },
  { name: "property", tag: [tags.propertyName, tags.attributeName], style: { color: "var(--term-cyan)" } },
  { name: "tag", tag: tags.tagName, style: { color: "var(--term-red)" } },
  { name: "invalid", tag: tags.invalid, style: { color: "var(--term-red)", textDecoration: "underline" } },
];
const PROSE: readonly TokenColor[] = [
  { name: "heading", tag: tags.heading, style: { color: "var(--term-blue)", fontWeight: "bold" } },
  { name: "link", tag: tags.link, style: { color: "var(--term-cyan)", textDecoration: "underline" } },
  { name: "emphasis", tag: tags.emphasis, style: { fontStyle: "italic" } },
  { name: "strong", tag: tags.strong, style: { fontWeight: "bold" } },
];

/** The colours of code, for the editor and for the code in an answer. */
export const tokenColors = [...CODE, ...PROSE];

// CSS variables remain live when the app switches between dark and light themes.
// Keep every editor color in this file, sharing the existing terminal and UI tokens.
export const codeLook: Extension = [
  // "fixed" popups are misplaced by the UI zoom. "absolute" ones are not, but a pane cuts them off at
  // its edge, so they are laid out inside the editor's own box.
  tooltips({ position: "absolute", tooltipSpace: (view) => view.scrollDOM.getBoundingClientRect() }),
  EditorView.theme({
    "&": {
      color: "var(--term-fg)",
      backgroundColor: "var(--term-bg)",
      fontSize: "var(--text-sm)",
      height: "100%",
    },
    "&.cm-focused": { outline: "none", boxShadow: "var(--focus-ring)" },
    ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "var(--leading-code)", overflow: "auto" },
    ".cm-content": { caretColor: "var(--accent)" },
    ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--accent)" },
    ".cm-selectionBackground, &.cm-focused .cm-selectionBackground, ::selection": {
      backgroundColor: "var(--term-selection)",
    },
    ".cm-gutters": {
      color: "var(--fg-muted)",
      backgroundColor: "var(--term-bg)",
      borderColor: "var(--border)",
    },
    ".cm-activeLine, .cm-activeLineGutter": { backgroundColor: "var(--editor-active-line)" },
    ".cm-selectionMatch": { backgroundColor: "var(--selection)" },
    ".cm-searchMatch": { backgroundColor: "var(--selection)", outline: "1px solid var(--warn)" },
    ".cm-searchMatch.cm-searchMatch-selected": { outline: "1px solid var(--accent)" },
    ".cm-matchingBracket": { backgroundColor: "var(--selection)", outline: "1px solid var(--border-strong)" },
    ".cm-panels, .cm-tooltip": {
      color: "var(--fg)",
      backgroundColor: "var(--surface)",
      borderColor: "var(--border)",
    },
    // CodeMirror gives its panels 300, which would lie over the app's dialogs (100) and menus (200).
    ".cm-panels": { zIndex: 1 },
    // A popup is cut to the editor's box (below); a tall hover text then scrolls inside it.
    ".cm-tooltip-hover": { overflow: "auto" },
    ".cm-textfield, .cm-button": {
      color: "var(--fg)",
      background: "var(--bg-2)",
      borderColor: "var(--border-strong)",
    },
    ".cm-tooltip-autocomplete > ul > li[aria-selected]": {
      color: "var(--fg)",
      backgroundColor: "var(--selection)",
    },
  }),
];

const tagStyle = ({ tag, style }: TokenColor): TagStyle => ({ tag, ...style });
export const codeStyle = HighlightStyle.define(tokenColors.map(tagStyle));
/** For the code inside a note whose own text has another look. */
export const fenceStyle = HighlightStyle.define(CODE.map(tagStyle));

// Apart from the look: a note's edit view puts its extensions where these stand.
export const codeColors: Extension = syntaxHighlighting(codeStyle);

export const codeTheme = [codeLook, codeColors];
