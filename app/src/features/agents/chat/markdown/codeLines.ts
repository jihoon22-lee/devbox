/** Stop early where only a fold threshold or estimated height matters. */
export function lineCount(code: string, limit = Infinity) {
  let lines = 1;
  let from = 0;
  while (lines < limit) {
    const end = code.indexOf("\n", from);
    if (end < 0) break;
    lines++;
    from = end + 1;
  }
  return lines;
}

/** The first lines of a closed, folded block without the newline after the fold. */
export function firstLines(code: string, count: number) {
  let at = -1;
  for (let line = 0; line < count; line++) {
    at = code.indexOf("\n", at + 1);
    if (at < 0) return code;
  }
  return code.slice(0, at);
}
