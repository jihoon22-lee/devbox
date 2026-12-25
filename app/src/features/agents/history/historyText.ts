import type { AgentHistoryFound } from "../../../rpc/gen/rpc";
import { codeOf, HIDDEN } from "../chat/unseen";
import { SEARCH_CHARS } from "../limits";

const HOW = new Map([
  ["merged", "병합함"],
  ["pullRequest", "PR로 끝냄"],
  ["discarded", "버림"],
  ["ended", "끝냄"],
  ["archived", "목록에서 정리"],
  ["imported", "가져옴"],
]);
export const howText = (how: string | null) => (how && HOW.get(how)) || "닫힘";

export const PART: Record<AgentHistoryFound["part"], string> = { title: "제목", instruction: "지시", answer: "답" };

/** "12월 23일 14:20", on the clock of this computer. */
export function closedText(ms: number, now = Date.now()): string {
  const at = new Date(ms);
  const two = (value: number) => String(value).padStart(2, "0");
  const year = at.getFullYear();
  return `${year === new Date(now).getFullYear() ? "" : `${year}년 `}${at.getMonth() + 1}월 ${at.getDate()}일 ${two(at.getHours())}:${two(at.getMinutes())}`;
}

/** Midnight of this computer at the start of a "YYYY-MM-DD", or of the day `later` days after it. */
export function dayStart(day: string | undefined, later = 0): number | undefined {
  const parts = /^(\d+)-(\d\d)-(\d\d)$/.exec(day ?? "");
  if (!parts) return undefined;
  // Not by the constructor, which takes a year below 100 for one of the last century.
  const at = new Date(2000, 0);
  at.setFullYear(Number(parts[1]), Number(parts[2]) - 1, Number(parts[3]) + later);
  const ms = at.getTime();
  return Number.isNaN(ms) ? undefined : ms;
}

export const questionText = (typed: string) => [...typed.trim()].slice(0, SEARCH_CHARS).join("").trimEnd();

/** A text of others on one line. `ranges`: what was found, in UTF-16 units of `text`. */
export function pieces(text: string, ranges: AgentHistoryFound["ranges"]): { text: string; hit: boolean }[] {
  const line = text.replace(/[\t\r\n]/g, " ");
  // Of the whole line: whether a character is seen depends on its neighbours.
  const hidden = [...line.matchAll(HIDDEN)];
  const shown = (from: number, to: number) => {
    let drawn = "";
    let at = from;
    for (const { 0: found, index } of hidden) {
      if (index < at || index >= to) continue;
      drawn += line.slice(at, index) + codeOf(found.codePointAt(0)!);
      at = index + found.length;
    }
    return drawn + line.slice(at, to);
  };
  const cut: { text: string; hit: boolean }[] = [];
  let at = 0;
  const add = (to: number, hit: boolean) => {
    if (to > at) cut.push({ text: shown(at, to), hit });
    at = Math.max(at, to);
  };
  for (const [from, to] of ranges) {
    if (from >= line.length || to <= from || to <= at) continue;
    add(from, false);
    add(Math.min(to, line.length), true);
  }
  add(line.length, false);
  return cut;
}

export const inOneLine = (text: string) =>
  pieces(text, [])
    .map((piece) => piece.text)
    .join("");
