/** The type of a note in the edit view. `.previewBody` in `notes.module.css` gives what is read the same. */
import { type Extension, Prec } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

const heading = (size: string, above: number, more = {}) => ({ fontSize: size, paddingTop: `${above}px`, ...more });
const dim = { color: "var(--fg-muted)" };
const code = { fontFamily: "var(--font-mono)", fontSize: "var(--text-sm)" };

// Space above and below by `padding` only: CodeMirror does not measure a margin.
export const look: Extension = Prec.high(
  EditorView.theme({
    "&": {
      color: "var(--fg)",
      backgroundColor: "var(--bg-0)",
      fontSize: "var(--text-md)",
      "--note-line": "var(--fg-subtle)",
    },
    ".cm-gutters": { display: "none" },
    ".cm-scroller": { fontFamily: "var(--font-sans)", lineHeight: "1.6" },
    ".cm-content": {
      maxWidth: "var(--note-width, 76ch)",
      margin: "0 auto",
      // The handle of a block stands on the left.
      padding: "var(--space-3) 24px var(--space-3) 48px",
    },
    ".cm-line": { position: "relative", padding: "0" },

    ".cm-note-mark": dim,
    ".cm-note-strong": { fontWeight: "700" },
    ".cm-note-emphasis": { fontStyle: "italic" },
    ".cm-note-struck": { textDecoration: "line-through" },
    ".cm-note-link": { color: "var(--accent)", textDecoration: "underline" },
    // `--bg-2` as it is on `--bg-0`, but the selection, which lies behind the text, shows through.
    ".cm-note-code": { ...code, backgroundColor: "color-mix(in srgb, var(--fg) 6%, transparent)", borderRadius: "3px" },
    ".cm-note-html, .cm-note-source": { ...code, ...dim },

    ".cm-note-heading": { fontWeight: "700" },
    ".cm-note-h1": heading("var(--text-2xl)", 16),
    ".cm-note-h2": heading("var(--text-xl)", 14),
    ".cm-note-h3": heading("var(--text-lg)", 10),
    ".cm-note-h4": heading("var(--text-md)", 8),
    ".cm-note-h5": heading("var(--text-md)", 8, dim),
    ".cm-note-h6": heading("var(--text-md)", 8, dim),

    // At the end of the line and out of its row, which stays as high and as wide as it is.
    ".cm-note-fold": {
      position: "absolute",
      width: "20px",
      height: "20px",
      marginLeft: "2px",
      padding: "0",
      border: "0",
      borderRadius: "var(--radius-sm)",
      background: "none",
      ...dim,
      cursor: "pointer",
      visibility: "hidden",
    },
    ".cm-line:hover .cm-note-fold, .cm-note-fold[aria-expanded=false]": { visibility: "visible" },
    ".cm-note-fold:hover": { backgroundColor: "var(--bg-2)" },
    ".cm-note-fold svg": { display: "block", margin: "auto", width: "16px", height: "16px" },
    ".cm-note-fold[aria-expanded=true] svg": { transform: "rotate(90deg)" },
    ".cm-note-properties": {
      ...dim,
      padding: "var(--space-1) 0",
      fontSize: "var(--text-sm)",
      overflow: "hidden",
      textOverflow: "ellipsis",
      whiteSpace: "nowrap",
    },
    ".cm-note-properties[data-opens]": { cursor: "pointer" },
    ".cm-note-properties span": { marginRight: "var(--space-2)", fontWeight: "700" },

    ".cm-note-callout": { "--note-fill": "color-mix(in srgb, var(--note-line) 8%, transparent)" },
    ".cm-note-callout-title": { fontWeight: "700" },
    ".cm-note-callout-icon": { textIndent: "0" },
    ".cm-note-callout-icon svg": { marginRight: "var(--space-2)", color: "var(--note-line)", verticalAlign: "-3px" },
    ".cm-note-tone-accent": { "--note-line": "var(--accent)" },
    ".cm-note-tone-ok": { "--note-line": "var(--ok)" },
    ".cm-note-tone-warn": { "--note-line": "var(--warn)" },
    ".cm-note-tone-danger": { "--note-line": "var(--danger)" },
    ".cm-note-tone-muted": { "--note-line": "var(--fg-muted)" },

    ".cm-note-indented": { paddingLeft: "var(--note-indent)" },
    ".cm-note-column": { display: "inline-block", minWidth: "24px", textIndent: "0", whiteSpace: "pre" },
    ".cm-note-bullet": dim,
    ".cm-note-column input": { width: "14px", height: "14px", margin: "0", verticalAlign: "-2px" },

    ".cm-note-block": { ...code, paddingLeft: "calc(var(--note-indent, 0px) + 12px)", paddingRight: "12px" },
    // Behind the selection, which would else not be seen in code.
    ".cm-note-block::before": {
      content: '""',
      position: "absolute",
      zIndex: "-10",
      inset: "0 0 0 var(--note-indent, 0px)",
      backgroundColor: "var(--bg-2)",
    },
    ".cm-content[aria-readonly=true] .cm-note-link": { cursor: "pointer" },
    ".cm-tooltip.cm-note-bubble": {
      display: "flex",
      alignItems: "center",
      gap: "var(--space-2)",
      maxWidth: "min(100%, 480px)",
      marginTop: "4px",
      padding: "var(--space-1) var(--space-1) var(--space-1) var(--space-2)",
      border: "1px solid var(--fg-subtle)",
      borderRadius: "var(--radius-md)",
      boxShadow: "var(--shadow-1)",
      fontSize: "var(--text-sm)",
    },
    // The cursor it belongs to is not seen either.
    "&:not(:focus-within) .cm-note-bubble": { visibility: "hidden" },
    ".cm-note-bubble span": { overflowWrap: "anywhere" },
    ".cm-note-bubble button": {
      flex: "none",
      padding: "0 var(--space-2)",
      border: "1px solid var(--fg-subtle)",
      borderRadius: "var(--radius-sm)",
      backgroundColor: "var(--bg-2)",
      cursor: "pointer",
    },
    ".cm-note-bubble button:hover": { backgroundColor: "var(--bg-3)" },
    ".cm-tooltip.cm-note-blocks": {
      minWidth: "180px",
      marginTop: "4px",
      padding: "var(--space-1)",
      border: "1px solid var(--fg-subtle)",
      borderRadius: "var(--radius-md)",
      boxShadow: "var(--shadow-2)",
      fontSize: "var(--text-md)",
    },
    ".cm-note-blocks input": {
      width: "100%",
      marginBottom: "var(--space-1)",
      padding: "0 var(--space-2)",
      height: "var(--row-md)",
      border: "1px solid var(--fg-subtle)",
      borderRadius: "var(--radius-sm)",
      backgroundColor: "var(--bg-0)",
    },
    ".cm-note-blocks ul": {
      position: "relative",
      margin: "0",
      padding: "0",
      // Eight rows.
      maxHeight: "calc(8 * var(--row-md))",
      overflow: "auto",
      listStyle: "none",
    },
    ".cm-note-blocks li": {
      height: "var(--row-md)",
      padding: "0 var(--space-2)",
      borderRadius: "var(--radius-sm)",
      lineHeight: "var(--row-md)",
      whiteSpace: "nowrap",
      cursor: "pointer",
    },
    ".cm-note-blocks li:hover": { backgroundColor: "var(--bg-3)" },
    // As in a menu: the tint alone is not seen well enough.
    ".cm-note-blocks li[aria-selected=true]": {
      backgroundColor: "var(--selection)",
      outline: "2px solid var(--accent)",
      outlineOffset: "-2px",
    },
    ".cm-note-blocks p": { margin: "0", padding: "0 var(--space-2)", ...dim },
    ".cm-note-blocks p:empty": { display: "none" },
    "@media (forced-colors: active)": {
      ".cm-note-blocks li[aria-selected=true]": {
        forcedColorAdjust: "none",
        color: "HighlightText",
        backgroundColor: "Highlight",
        outlineColor: "Highlight",
      },
    },
    ".cm-note-handle": {
      position: "absolute",
      display: "flex",
      justifyContent: "flex-end",
      width: "44px",
      height: "24px",
    },
    ".cm-note-handle[hidden]": { display: "none" },
    ".cm-note-handle button": {
      width: "20px",
      padding: "0",
      border: "0",
      borderRadius: "var(--radius-sm)",
      background: "none",
      ...dim,
    },
    ".cm-note-plus": { cursor: "pointer" },
    ".cm-note-grip": { cursor: "grab", touchAction: "none" },
    ".cm-note-handle button:hover": { backgroundColor: "var(--bg-2)" },
    ".cm-note-handle svg": { display: "block", margin: "auto", width: "16px", height: "16px" },
    // Over all else during a drag, so that the pointer looks the same everywhere.
    ".cm-note-handle[data-drag] .cm-note-grip::before": { content: '""', position: "fixed", inset: "0" },
    ".cm-note-handle[data-drag=yes] .cm-note-grip": { cursor: "grabbing" },
    ".cm-note-handle[data-drag=no] .cm-note-grip": { cursor: "not-allowed" },
    ".cm-note-drop": {
      position: "absolute",
      left: "46px",
      marginTop: "-1px",
      borderTop: "2px solid var(--accent)",
      pointerEvents: "none",
    },
    ".cm-note-rule::after": {
      content: '""',
      position: "absolute",
      inset: "calc(50% - 0.5px) 0 auto var(--note-indent, 0px)",
      height: "1px",
      backgroundColor: "var(--note-line)",
    },
  }),
);
