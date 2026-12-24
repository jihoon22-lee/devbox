/**
 * Characters that are not seen, or that change what is seen around them, as the inside of a class of a
 * regular expression with the `u` flag. A tab and a line feed are among them, and so are the Hangul fillers and
 * the grapheme joiner, which Unicode counts as letters and a mark.
 */
export const UNSEEN_CLASS = "\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}\\u034F\\u115F\\u1160\\u3164\\uFFA0";
