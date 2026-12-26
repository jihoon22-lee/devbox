import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import type { LanguageSupport, syntaxTree } from "@codemirror/language";
import { languages } from "@codemirror/language-data";

/** `@lezer/common` and `@lezer/markdown` are not packages of the app: their types come from what gives them. */
export type SyntaxNode = ReturnType<typeof syntaxTree>["topNode"];
type Extensions = NonNullable<NonNullable<Parameters<typeof markdown>[0]>["extensions"]>;
type Rules = Exclude<Extensions, readonly unknown[]>;

/** So much is looked at behind `[[…]]`. A link that is longer is none. */
const LOOKED_AT = 4000;
/** Blanks, at most one line end among them. Nothing follows in the pattern that could want one of them back. */
const GAP = /[\t\v\f ]*\n?[\t\v\f ]*/y;
const PUNCTUATION = /[!-/:-@[-`{-~]/;

/**
 * The target in the `(…)` that `text` begins with, by the rules of the daemon's parser (`scan_inline_link`
 * of pulldown-cmark). One pass from left to right: a note is parsed while it is typed.
 */
function target(text: string): { from: number; to: number; end: number } | null {
  const gap = (at: number) => {
    GAP.lastIndex = at;
    return at + (GAP.exec(text)?.[0].length ?? 0);
  };
  const escaped = (at: number) => text[at] === "\\" && PUNCTUATION.test(text[at + 1] ?? "");
  /** Behind the `close` that ends what begins at `at`; -1 without one, or when one of `never` comes first. */
  const closed = (at: number, close: string, never: string) => {
    for (let i = at + 1; i < text.length; i++) {
      const char = text[i] ?? "";
      if (char === close) return i + 1;
      if (never.includes(char)) return -1;
      if (escaped(i)) i++;
    }
    return -1;
  };

  const from = gap(1);
  let to = from;
  if (text[from] === "<") to = closed(from, ">", "<\n");
  else {
    let open = 0;
    for (; to < text.length && (text[to] ?? "") > " "; to++) {
      if (escaped(to)) to++;
      else if (text[to] === "(") open++;
      else if (text[to] === ")" && --open < 0) break;
    }
    if (open > 0) return null;
  }
  if (to < 0) return null;
  let end = gap(to);
  const quote = /["'(]/.exec(text[end] ?? "")?.[0];
  if (quote) {
    const title = quote === "(" ? closed(end, ")", quote) : closed(end, quote, "");
    if (title < 0) return null;
    end = gap(title);
  }
  return text[end] === ")" ? { from, to, end } : null;
}

/** The daemon's `may_link`: a name its index cannot read stays text. */
function readable(name: string): boolean {
  const [note = "", heading = ""] = name.split(/#(.*)/s).map((part) => part.trim());
  if (!note || name.endsWith("\\")) return !note && !!heading && !name.endsWith("\\");
  return !/[\\:]/.test(note) && !note.split("/").some((part) => !part || part === "." || part === "..");
}

/** Where a note is read otherwise than Lezer reads GFM, so that the editor shows what the daemon draws. */
const rules: Rules = {
  remove: ["Subscript", "Superscript", "Emoji"],
  defineNodes: ["WikiLink", "WikiLinkMark"],
  parseInline: [
    {
      // As in Lezer, but looked for at the first blank of a run only. Lezer looks from each one of them to the
      // end of the run, which takes seconds for a long one.
      name: "HardBreak",
      parse(cx, next, pos) {
        let end = pos + 1;
        if (next === 32 && cx.char(pos - 1) !== 32) while (cx.char(end) === 32) end++;
        const breaks = cx.char(end) === 10 && (next === 92 || end > pos + 1);
        return breaks ? cx.addElement(cx.elt("HardBreak", pos, end + 1)) : -1;
      },
    },
    {
      name: "WikiLink",
      before: "Link",
      parse(cx, next, pos) {
        if (next !== 91 || cx.char(pos + 1) !== 91 || cx.char(pos - 1) === 33) return -1;
        const inner = /^([^[\]\n]+)\]\]/.exec(cx.slice(pos + 2, cx.end))?.[1];
        if (inner === undefined) return -1;
        const from = pos + 2;
        const end = from + inner.length + 2;
        // A Markdown link that is written out wins over a wiki link.
        const text = cx.char(end) === 40 ? cx.slice(end, Math.min(cx.end, end + LOOKED_AT)) : "";
        const written = text && target(text);
        if (written) {
          if (!/^<?(?:https?:\/\/|devbox:)/i.test(text.slice(written.from, written.to))) return -1;
          const mark = (at: number) => cx.elt("LinkMark", at, at + 1);
          const url = cx.elt("URL", end + written.from, end + written.to);
          const last = end + written.end;
          return cx.addElement(cx.elt("Link", pos, last + 1, [mark(pos), mark(end - 1), mark(end), url, mark(last)]));
        }
        const bar = inner.indexOf("|");
        if (!readable(bar < 0 ? inner : inner.slice(0, bar))) return -1;
        // What is shown: the alias, or the name when there is none or an empty one.
        const alias = bar >= 0 && !!inner.slice(bar + 1).trim();
        const marks = [
          cx.elt("WikiLinkMark", pos, alias ? from + bar + 1 : from),
          cx.elt("WikiLinkMark", alias || bar < 0 ? end - 2 : from + bar, end),
        ];
        return cx.addElement(cx.elt("WikiLink", pos, end, marks));
      },
    },
  ],
  parseBlock: [
    {
      name: "LazyList",
      // Outside the list or quote that holds a paragraph, a list mark begins an item whatever its number
      // (CommonMark). Lezer takes such a line for more of the paragraph.
      endLeaf: (cx, line) =>
        (line as { depth?: number }).depth! < cx.depth &&
        /^(?:[-*+]|\d{1,9}[.)])(?=[ \t]|$)/.test(line.text.slice(line.pos)),
    },
  ],
};

const support = markdown({ base: markdownLanguage, codeLanguages: languages, extensions: rules });

/** The language of a note, with that of the code in its fences. */
export const noteLanguage = (): Promise<LanguageSupport> => Promise.resolve(support);

/** The same rules without the languages in fences: for a piece of a note. */
export const noteParser: LanguageSupport["language"]["parser"] = markdown({
  base: markdownLanguage,
  extensions: rules,
}).language.parser;
