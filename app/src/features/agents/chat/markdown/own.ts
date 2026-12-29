/**
 * A part of a text by itself. The engine keeps a slice as a place in the text it was cut from: an answer grows, and
 * each block that was cut out of it on the way would hold all of the answer as it was then.
 */
export const own = (part: string) => ` ${part}`.slice(1);

/** A long answer is checked on each append. V8 compares an equal slice faster than startsWith.
 * The slice is temporary, and equality still checks every UTF-16 code unit of the prefix. */
export const hasPrefix = (text: string, prefix: string) =>
  text.length >= prefix.length && text.slice(0, prefix.length) === prefix;
