/**
 * "오늘 한 일" in a daily note: the daemon writes anew all that stands between its two lines (`replace_summary` in
 * `crates/notes/src/daily.rs`), so a block that gets in there is lost the next time.
 */
import type { Text } from "@codemirror/state";

const START = "<!-- devbox:summary:";
const END = "<!-- /devbox:summary -->";
/** Numbers and blanks in front change when the items of a list change places. */
const LEAD = /^[ \t]*(?:(?:[-*+]|\d{1,9}[.)])(?=[ \t]|$))?[ \t]*/;

interface Part {
  start: string;
  lines: string[];
}

/** The parts that have both their lines, as the daemon finds them, and how many of these lines stand alone. */
function parts(text: string): { whole: Part[]; starts: number; ends: number } {
  const whole: Part[] = [];
  let [starts, ends] = [0, 0];
  let open: Part | undefined;
  for (const full of text.split("\n")) {
    const line = full.trimEnd();
    if (line.startsWith(START) && line.endsWith("-->")) {
      if (open) starts++;
      open = { start: line, lines: [] };
    } else if (line === END) {
      if (open) whole.push(open);
      else ends++;
      open = undefined;
    } else if (line) open?.lines.push(line.replace(LEAD, ""));
  }
  return { whole, starts: open ? starts + 1 : starts, ends };
}

/** Whether there is nothing in a part that was not in the other one. */
function within(part: Part, other: Part): boolean {
  if (part.start !== other.start) return false;
  const left = new Map<string, number>();
  for (const line of other.lines) left.set(line, (left.get(line) ?? 0) + 1);
  return part.lines.every((line) => {
    const count = left.get(line) ?? 0;
    left.set(line, count - 1);
    return count > 0;
  });
}

/** The parts of each PC together, in their order. */
const byPc = (all: readonly Part[]) =>
  all.toSorted((one, other) => Number(one.start > other.start) - Number(one.start < other.start));

/** Whether these parts stay whole when blocks have changed places, and nothing has got into one of them. */
export function keepsSummary(before: Text, after: Text): boolean {
  const text = before.toString();
  if (!text.includes(START)) return true;
  const [was, now] = [parts(text), parts(after.toString())];
  if (now.starts > was.starts || now.ends > was.ends) return false;
  if (now.whole.length !== was.whole.length)
    return now.whole.every((part) => was.whole.some((other) => within(part, other)));
  // The daemon writes the first one of a PC only: what was in the second must not get into it.
  const others = byPc(was.whole);
  return byPc(now.whole).every((part, index) => within(part, others[index] as Part));
}
