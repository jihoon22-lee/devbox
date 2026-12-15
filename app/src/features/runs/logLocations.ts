// Start once per unquoted token instead of rescanning every suffix on failure.
// A Windows drive can also follow an assignment, e.g. file=C:\src\app.ts:8.
const location =
  /("([^"\r\n]+)"|'([^'\r\n]+)'|(?:[A-Za-z]:[\\/]|(?<=^|[\s"'<>()[\]{}]))[^\s"'<>()[\]{}:]+):([1-9]\d*)(?::([1-9]\d*))?/gu;
const maxCoordinate = 0xffff_ffff; // observe.resolve_location takes u32 values.

/** UTF-16 offsets into the same plain text that the styled spans consume. */
export function* logLocations(plain: string, truncated = false) {
  for (const match of plain.matchAll(location)) {
    const start = match.index;
    const end = start + match[0].length;
    const path = match[2] ?? match[3] ?? match[1]!;
    if (plain[start - 1] === ":" || /^[a-z][a-z0-9+.-]*:\/\//i.test(path)) continue;
    if (truncated && (end === plain.length || (end === plain.length - 1 && plain[end] === ":"))) continue;
    const line = Number(match[4]);
    const column = match[5] === undefined ? undefined : Number(match[5]);
    if (line > maxCoordinate || (column !== undefined && column > maxCoordinate)) continue;
    yield { start, end, label: match[0], path, line, column };
  }
}
