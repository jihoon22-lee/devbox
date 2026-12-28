import {
  parser as commonmark,
  GFM,
  type InlineContext,
  type MarkdownConfig,
  type MarkdownParser,
} from "@lezer/markdown";

// Korean, Han and kana letters count as punctuation beside `**`: a particle follows the closing marks.
const cjk = /[\u1100-\u11ff\u3040-\u30ff\u3130-\u318f\u3400-\u9fff\uac00-\ud7af\uff00-\uffef]/;
const punctuation = /[\p{S}|\p{P}]/u;
const space = /\s|^$/;
// One object: an opener and a closer pair only when they share it.
const strong = { resolve: "StrongEmphasis", mark: "EmphasisMark" };
const STAR = 42;

const chatInline: MarkdownConfig = {
  parseInline: [
    {
      // HardBreak scans to the end of a run at *each* space if it finds no newline.
      // Ordinary spaces have no token. Skip the run, leaving real breaks to the grammar.
      name: "PlainSpaces",
      before: "HardBreak",
      parse(cx, next, start) {
        if (next !== 32 || cx.char(start + 1) !== 32) return -1;
        let end = start + 2;
        while (cx.char(end) === 32) end++;
        return cx.char(end) === 10 ? -1 : end;
      },
    },
    {
      name: "CjkStrong",
      before: "Emphasis",
      parse(cx: InlineContext, next: number, start: number) {
        if (next !== STAR || cx.char(start + 1) !== STAR || cx.char(start + 2) === STAR || cx.char(start - 1) === STAR)
          return -1;
        const before = cx.slice(start - 1, start);
        const after = cx.slice(start + 2, start + 3);
        const open =
          !space.test(after) &&
          (!punctuation.test(after) || space.test(before) || punctuation.test(before) || cjk.test(before));
        const close =
          !space.test(before) &&
          (!punctuation.test(before) || space.test(after) || punctuation.test(after) || cjk.test(after));
        return cx.addDelimiter(strong, start, start + 2, open, close);
      },
    },
  ],
};

export const parser: MarkdownParser = commonmark.configure([GFM, chatInline]);
