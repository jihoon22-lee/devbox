/**
 * Characters that are not seen, or that change what is seen around them, as the inside of a class of a
 * regular expression with the `u` flag. A tab and a line feed are among them, and so are the Hangul fillers and
 * the grapheme joiner, which Unicode counts as letters and a mark.
 */
export const UNSEEN_CLASS = "\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}\\u034F\\u115F\\u1160\\u3164\\uFFA0";

/** What a zero width joiner or non-joiner joins: pictures, and letters of the scripts that write them. */
const JOINED = `[\\p{Extended_Pictographic}\\p{Emoji_Modifier}\\uFE0F${[
  "Arabic",
  "Syriac",
  "Nko",
  "Devanagari",
  "Bengali",
  "Gurmukhi",
  "Gujarati",
  "Oriya",
  "Tamil",
  "Telugu",
  "Kannada",
  "Malayalam",
  "Sinhala",
  "Myanmar",
  "Khmer",
  "Mongolian",
]
  .map((script) => `\\p{Script_Extensions=${script}}`)
  .join("")}]`;
const JOINER = "[\\u200C\\u200D]";
/** Variation selectors, which choose how the character before them looks. */
const SELECTOR = "[\\u180B-\\u180D\\u180F\\uFE00-\\uFE0F\\u{E0100}-\\u{E01EF}]";
const SELECTED = "[\\p{Emoji}\\p{Extended_Pictographic}\\p{Ideographic}\\p{Sm}\\p{Script=Mongolian}]";

/** What is shown by its number, so that nothing stands in a text that its reader does not see. */
export const HIDDEN = new RegExp(
  [
    // With the places of the tag block that have no character, and the one that stands for an object.
    `(?![\\t\\n]|${JOINER})[${UNSEEN_CLASS}\\u{E0000}-\\u{E007F}\\uFFFC]`,
    // A joiner that does not stand between two that it joins.
    `(?<!${JOINED})${JOINER}`,
    `${JOINER}(?!${JOINED})`,
    // A selector with nothing to choose for.
    `(?<!${SELECTED})${SELECTOR}`,
    `(?<=${SELECTOR})${SELECTOR}`,
  ].join("|"),
  "gu",
);

export const codeOf = (code: number) => `\\u{${code.toString(16)}}`;

const byNumber = (char: string) => codeOf(char.codePointAt(0)!);

const IN_A_NAME = new RegExp(`[\\t\\n]|${HIDDEN.source}`, "gu");
/** A name or a value that others gave. It stands in one line, so a tab and a line feed are shown as well. */
export const shown = (text: string) => text.replace(IN_A_NAME, byNumber);

const UNSEEN = new RegExp(`[${UNSEEN_CLASS}]`, "gu");
/** Each unseen character by its number, also one that joins: of a path, every character counts. */
export const numbered = (text: string) => text.replace(UNSEEN, byNumber);
