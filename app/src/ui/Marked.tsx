import type { ReactNode } from "react";

export function Marked({ text, ranges }: { text: string; ranges?: readonly (readonly [number, number])[] }): ReactNode {
  let at = 0;
  const parts = [];
  for (const [from, to] of ranges ?? []) {
    if (from < at || to <= from || to > text.length) continue;
    parts.push(text.slice(at, from), <mark key={from}>{text.slice(from, to)}</mark>);
    at = to;
  }
  parts.push(text.slice(at));
  return parts;
}
