/**
 * Characters that are not seen, or that change what is seen around them, as the inside of a class of a
 * regular expression with the `u` flag. A tab and a line feed are among them.
 */
export const UNSEEN_CLASS = "\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}";
