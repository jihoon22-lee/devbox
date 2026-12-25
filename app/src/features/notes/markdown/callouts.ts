/** Callouts: quotes whose first line begins with `[!말]`. */
import type { IconName } from "../icons";

export interface CalloutKind {
  label: string;
  tone: "accent" | "ok" | "warn" | "danger" | "muted";
  icon: IconName;
}

const FIRST = /^[ \t]{0,4}\[!([^[\]\s]{1,40})\]([+-]?)(?:[ \t]+(.*))?$/u;

/**
 * What stands behind the `>` of the first line of a quote. `[!말]` (1 to 40 characters), the sign to fold and a
 * blank or the end of the line have to come in this order: `[!말](주소)` is a link.
 */
export function readCallout(text: string): { word: string; fold: "" | "+" | "-"; title: string } | null {
  const [, word, fold = "", title = ""] = FIRST.exec(text) ?? [];
  return word ? { word, fold: fold as "" | "+" | "-", title: title.trim() } : null;
}

/**
 * The callout that a top-level quote with this first line is. `from`..`to` is `[!말]` in the line, with its sign
 * and the blanks around it, less the one that belongs to the `>`.
 */
export function calloutOn(line: string) {
  const quote = /^ {0,3}>/.exec(line)?.[0].length;
  const found = quote ? readCallout(line.slice(quote)) : null;
  if (!quote || !found) return null;
  const from = /[ \t]/.test(line.charAt(quote)) ? quote + 1 : quote;
  return { ...found, from, to: from + (/^[ \t]*\S+[ \t]*/.exec(line.slice(from))?.[0].length ?? 0) };
}

const KINDS: [words: string, label: string, tone: CalloutKind["tone"], icon: IconName][] = [
  ["note", "안내", "accent", "info"],
  ["info", "정보", "accent", "info"],
  ["abstract summary tldr", "요약", "accent", "info"],
  ["example", "예시", "accent", "info"],
  ["important", "중요", "accent", "info"],
  ["todo", "할 일", "accent", "check"],
  ["question help faq", "질문", "accent", "question"],
  ["tip hint", "팁", "ok", "info"],
  ["success check done", "완료", "ok", "check"],
  ["warning caution attention", "주의", "warn", "warning"],
  ["danger error", "위험", "danger", "stop"],
  ["bug", "버그", "danger", "stop"],
  ["failure fail missing", "실패", "danger", "stop"],
  ["quote cite", "인용", "muted", "quote"],
];
const kinds = new Map(
  KINDS.flatMap(([words, label, tone, icon]) => words.split(" ").map((word) => [word, { label, tone, icon }] as const)),
);

/** Capital letters or small ones. A word that is not known is its own name. */
export function calloutKind(word: string): CalloutKind {
  return kinds.get(word.toLowerCase()) ?? { label: word, tone: "accent", icon: "info" };
}
