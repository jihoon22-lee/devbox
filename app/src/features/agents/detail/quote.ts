import type { DiffRange } from "../../../ui/diff";

/** A turn difference need not carry line numbers. Never infer numbers from its displayed rows. */
export function turnQuote(
  where: { task: string; turn: string; path: string },
  selection: DiffRange | { text: string },
) {
  const { task, turn, path } = where;
  const range = "side" in selection ? { side: selection.side, from: selection.from, to: selection.to } : {};
  return { source: { kind: "turn" as const, task, turn, path, ...range }, raw: selection.text };
}

/** `text` in a fence that is longer than any in it. */
export function fenced(text: string): string {
  let longest = 2;
  for (const [run] of text.matchAll(/`+/g)) longest = Math.max(longest, run.length);
  const fence = "`".repeat(longest + 1);
  return `${fence}\n${text}\n${fence}`;
}
export function quoteForPrompt(path: string, range: DiffRange) {
  const where = range.from === range.to ? `L${range.from}` : `L${range.from}-${range.to}`;
  const which = range.side === "old" ? " (변경 전)" : "";
  const pathFence = "`".repeat(Math.max(1, ...Array.from(path.matchAll(/`+/g), (match) => match[0].length + 1)));
  return `${pathFence}${path}${pathFence} ${where}${which}:\n${fenced(range.text)}\n`;
}
