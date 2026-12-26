// Limits of the daemon that the app keeps to as well: the same numbers as there.

/** Bytes of one instruction, with all that is quoted in it. */
export const INPUT_BYTES = 64 * 1024;
/** Bytes of a text that is masked at once. */
export const MASK_BYTES = 256 * 1024;
export const IMAGE_BYTES = 10 * 1024 * 1024;
export const IMAGE_COUNT = 8;
export const PIECE_BYTES = 512 * 1024;
/** Quotes beside one draft. Only the app counts them. */
export const QUOTES = 20;

export const IMPORT = true;
export const HANDOVER = true;

/** Characters of what is looked for in past conversations. */
export const SEARCH_CHARS = 200;
/** Tasks of one request to delete, and of one question which of them were deleted. */
export const DELETED_AT_ONCE = 200;
export const ASKED_AT_ONCE = 500;
