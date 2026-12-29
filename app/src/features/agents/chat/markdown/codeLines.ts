import type { SyntaxNode } from "@lezer/common";

/** Nested code leaves out indentation, quote marks and fence lines. */
const pieces = (node: SyntaxNode) => node.getChildren("CodeText");

export function codeText(node: SyntaxNode, text: string) {
  return pieces(node)
    .map((part) => text.slice(part.from, part.to))
    .join("")
    .replace(/\n$/, "");
}

/** Count only the characters that the renderer includes before the saved source position. */
export function codeOffset(node: SyntaxNode, at: number) {
  let offset = 0;
  for (const part of pieces(node)) {
    if (part.from >= at) break;
    offset += Math.min(at, part.to) - part.from;
  }
  return offset;
}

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
