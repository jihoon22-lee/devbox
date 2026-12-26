import type { Text } from "@codemirror/state";

/**
 * Where the body of a note starts, by the daemon's `frontmatter::parse`: after the line break of the
 * closing `---`. 0 without front matter or when it is never closed.
 */
export function frontEnd(doc: Text): number {
  if (doc.lines < 2 || doc.line(1).text !== "---") return 0;
  let number = 1;
  for (const lines = doc.iterLines(2); !lines.next().done; ) {
    number += 1;
    if (lines.value === "---") return Math.min(doc.line(number).to + 1, doc.length);
  }
  return 0;
}
