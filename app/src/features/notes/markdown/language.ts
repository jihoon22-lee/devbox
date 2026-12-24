import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import type { LanguageSupport, syntaxTree } from "@codemirror/language";
import { languages } from "@codemirror/language-data";

/** `@lezer/common` and `@lezer/markdown` are not packages of the app: their types come from what gives them. */
export type SyntaxNode = ReturnType<typeof syntaxTree>["topNode"];
type Extensions = NonNullable<NonNullable<Parameters<typeof markdown>[0]>["extensions"]>;
type Rules = Exclude<Extensions, readonly unknown[]>;

/** `(…)` behind the text of a link: the target, bare or in `<>`, and perhaps a title. */
const TARGET = (() => {
  const piece = String.raw`(?:\\\S|[^\s()\\]|\((?:\\\S|[^\s()\\])*\))`;
  const title = String.raw`"(?:\\[^]|[^"\\])*"|'(?:\\[^]|[^'\\])*'|\((?:\\[^]|[^()\\])*\)`;
  return new RegExp(String.raw`^\(\s*(<[^<>\n]*>|(?!<)${piece}+)?(?:\s+(?:${title}))?\s*\)`);
})();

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
      name: "WikiLink",
      before: "Link",
      parse(cx, next, pos) {
        if (next !== 91 || cx.char(pos + 1) !== 91 || cx.char(pos - 1) === 33) return -1;
        const inner = /^([^[\]\n]+)\]\]/.exec(cx.slice(pos + 2, cx.end))?.[1];
        if (inner === undefined) return -1;
        const from = pos + 2;
        const end = from + inner.length + 2;
        const [written, url = ""] = (cx.char(end) === 40 && TARGET.exec(cx.slice(end, cx.end))) || [];
        // A Markdown link that is written out wins over a wiki link.
        if (written) {
          if (!/^<?(?:https?:\/\/|devbox:)/i.test(url)) return -1;
          const at = end + written.indexOf(url);
          const last = end + written.length - 1;
          const mark = (from: number) => cx.elt("LinkMark", from, from + 1);
          const parts = [mark(pos), mark(end - 1), mark(end), cx.elt("URL", at, at + url.length), mark(last)];
          return cx.addElement(cx.elt("Link", pos, last + 1, parts));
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
