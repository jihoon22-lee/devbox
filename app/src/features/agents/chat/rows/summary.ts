// What the folded line of a row says. Characters are shown as the tool or the daemon wrote them: an escaped one
// is never turned into the real one, which could reorder or hide what stands beside it.
import type { ChatFile, ChatItemBody } from "../../../../rpc/gen/rpc";
import { cutText } from "../chatText";

const LINE = 200;
const TAIL_LINES = 40;
const TAIL_CHARS = 8000;
/** Deeper than this the space before a line grows no more: 64KiB of "[" would become gigabytes. */
const DEEPEST = 20;

const isSecondHalf = (code: number) => (code & 0xfc00) === 0xdc00;

/** The first line that is not blank, with " …" when more follows. */
export function firstLine(text: string, max = LINE): string {
  const start = /\S/.exec(text)?.index;
  if (start === undefined) return "";
  const from = text.lastIndexOf("\n", start) + 1;
  const newline = text.indexOf("\n", from);
  const end = newline < 0 ? text.length : newline;
  if (end - from <= max) return text.slice(from, end) + (/\S/.test(text.slice(end)) ? " …" : "");
  const cut = from + max;
  return `${text.slice(from, isSecondHalf(text.charCodeAt(cut)) ? cut - 1 : cut)} …`;
}

const SHELL = /^(?:\/(?:usr\/)?bin\/)?(?:ba|z)?sh -l?c /;
/** One piece of a shell word: '…', "…", \' or characters that mean nothing to a shell. */
const PIECE = /'([^']*)'|"((?:[^"\\$`]|\\[^\n])*)"|\\(')|([\w@%+=:,./-]+)/y;

/** The command a tool gave to a shell, or all of it when it cannot be taken apart for certain. */
export function commandLine(command: string): string {
  const shell = SHELL.exec(command)?.[0];
  if (!shell) return command;
  let inner = "";
  PIECE.lastIndex = shell.length;
  while (PIECE.lastIndex < command.length) {
    const piece = PIECE.exec(command);
    if (!piece) return command;
    inner += piece[1] ?? piece[2]?.replace(/\\(["\\$`])/g, "$1") ?? piece[3] ?? piece[4];
  }
  return inner || command;
}

/** Tools without a server whose names say little. */
const NAMES: Record<string, string> = { webSearch: "웹 검색", imageGeneration: "이미지 만들기" };

export const toolName = ({ name, server }: Extract<ChatItemBody, { kind: "tool" }>): string =>
  server ? `${server} · ${name}` : (NAMES[name] ?? name);

const SUBJECTS = ["file_path", "pattern", "query", "path", "url", "command", "description", "prompt"];

/** What a search looks for, or the prompt of a picture: not every tool is given JSON. */
function isPlain(input: string): boolean {
  if (!/^\s*[{[]/.test(input)) return true;
  // The daemon cut this one, which was JSON.
  if (input.includes("\n…\n")) return false;
  try {
    JSON.parse(input);
    return false;
  } catch {
    return true;
  }
}

/**
 * The thing a tool works on, and its name in the input. Only \" \\ and \/ are undone. An input that is no
 * JSON is the thing itself, without a name.
 */
export function subjectOf(input: string): { name: string; text: string } | undefined {
  // The input may have been cut in the middle, so it is read until something is no JSON.
  const token = /\s*(?:"([^"\\]*(?:\\[^][^"\\]*)*)"?|([{}[\],:])|[-+.\w]+)/y;
  const found = new Map<string, string>();
  let depth = 0;
  let name: string | undefined;
  for (let match = token.exec(input); match; match = token.exec(input)) {
    const [, text, mark] = match;
    if (depth === 0 && mark !== "{") break;
    if (mark === "{" || mark === "[") depth++;
    else if (mark === "}" || mark === "]") depth--;
    else if (mark === "," && depth === 1) name = undefined;
    else if (text !== undefined && depth === 1) {
      if (name === undefined) name = text;
      else if (text.trim() && !found.has(name)) found.set(name, text);
    }
    // JSON has no line break in a text: here is the cut, and what follows it may belong anywhere.
    if (depth === 0 || text?.includes("\n")) break;
  }
  const best = SUBJECTS.find((each) => found.has(each)) ?? found.keys().next().value;
  if (best !== undefined) return { name: best, text: found.get(best)!.replace(/\\(["\\/])/g, "$1") };
  return input.trim() && isPlain(input) ? { name: "", text: input } : undefined;
}

export function toolSubject(input: string): string | undefined {
  return subjectOf(input)?.text;
}

/** Breaks the lines of JSON and indents them. What is no JSON comes back as it is. */
export function indented(json: string): string {
  try {
    JSON.parse(json);
  } catch {
    return json;
  }
  const line = (depth: number) => `\n${"  ".repeat(Math.min(depth, DEEPEST))}`;
  let out = "";
  let depth = 0;
  // A text, a mark, or anything else up to the next of them.
  for (const [part] of json.matchAll(/"[^"\\]*(?:\\.[^"\\]*)*"|[[{]\s*[\]}]|[{}[\],:]|[^\s"{}[\],:]+/g)) {
    if (part === "{" || part === "[") out += part + line(++depth);
    else if (part === "}" || part === "]") out += line(--depth) + part;
    else if (part === ",") out += part + line(depth);
    else if (part === ":") out += ": ";
    else out += /^[[{]/.test(part) ? part.replace(/\s/g, "") : part;
  }
  return out;
}

/** The lines the changes add and take away, counted as they stand: not every tool writes "@@" lines. */
export function changed(files: ChatFile[]): { added: number; removed: number } | undefined {
  if (files.some((file) => file.leftOut > 0)) return undefined;
  const count = (mark: string) =>
    files.reduce((sum, { diff }) => sum + diff.split("\n").filter((each) => each.startsWith(mark)).length, 0);
  return { added: count("+"), removed: count("-") };
}

/** Whether a row is unfolded before anyone pressed it. */
export function startsOpen(body: ChatItemBody): boolean {
  // What a tool answers to its own command is what was asked for.
  return (
    (body.kind === "preparation" && body.status === "failed") || (body.kind === "tool" && body.name.startsWith("/"))
  );
}

/** The run that a call of Devbox's own tool started. */
export function runOf(body: Extract<ChatItemBody, { kind: "tool" }>): string | undefined {
  if (body.status !== "done" || !body.name.endsWith("devbox_run_task")) return undefined;
  try {
    const { id } = JSON.parse(body.output.text) as { id?: unknown };
    return typeof id === "string" && id ? id : undefined;
  } catch {
    return undefined;
  }
}

/** The end of an output, where the reason of a failure stands. `lines`: of the whole text. */
export function tail(text: string): { shown: string; lines: number; cut: boolean } {
  // A break at the very end begins no line.
  const end = text.endsWith("\n") ? text.length - 1 : text.length;
  let lines = text ? 1 : 0;
  for (let at = text.indexOf("\n"); at >= 0 && at < end; at = text.indexOf("\n", at + 1)) lines++;
  let from = 0;
  if (lines > TAIL_LINES) {
    let at = end;
    for (let line = 0; line < TAIL_LINES; line++) at = text.lastIndexOf("\n", at - 1);
    from = at + 1;
  }
  if (text.length - from > TAIL_CHARS) {
    from = text.length - TAIL_CHARS;
    if (isSecondHalf(text.charCodeAt(from))) from++;
  }
  return { shown: text.slice(from), lines, cut: from > 0 };
}

/** Which lines of an output are in its `tail`. Of the first one it may have only the end. */
export function endText(text: string, { shown, lines }: ReturnType<typeof tail>): string {
  const partly = text[text.length - shown.length - 1] !== "\n";
  const whole = tail(shown).lines - (partly ? 1 : 0);
  if (whole > 0) return cutText("마지막", whole, lines - whole);
  return lines > 1 ? `마지막 줄의 끝만 보입니다 · 나머지 ${lines - 1}줄` : "마지막 줄의 끝만 보입니다";
}
