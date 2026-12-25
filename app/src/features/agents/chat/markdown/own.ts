/**
 * A part of a text by itself. The engine keeps a slice as a place in the text it was cut from: an answer grows, and
 * each block that was cut out of it on the way would hold all of the answer as it was then.
 */
export const own = (part: string) => ` ${part}`.slice(1);
