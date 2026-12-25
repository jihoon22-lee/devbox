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
    ".cm-note-handle": {
      position: "absolute",
      display: "flex",
      justifyContent: "flex-end",
      width: "44px",
      height: "24px",
    },
    ".cm-note-handle[hidden]": { display: "none" },
    ".cm-note-grip": {
      width: "20px",
      padding: "0",
      border: "0",
      borderRadius: "var(--radius-sm)",
      background: "none",
      ...dim,
      cursor: "grab",
      touchAction: "none",
    },
    ".cm-note-grip:hover": { backgroundColor: "var(--bg-2)" },
    ".cm-note-grip svg": { display: "block", margin: "auto", width: "16px", height: "16px" },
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
