// What is picked somewhere and goes along with an instruction: where it is from and its text, in which the stored
// secrets are masked. Pure.
import type { ContextSource } from "../../../rpc/gen/rpc";
import { shown } from "../chat/unseen";
import { formatInstruction, nameOf } from "../context/model";
import { fenced, quoteForPrompt, showControls } from "../detail/quote";

/** Claude can expand a file word even inside copied text. Never rewrite the instruction. */
export function claudeFiles(text: string) {
  const paths = [...new Set(text.match(/(?<![\p{L}\p{N}_.+-])@[^\s@"'`<>]+/gu) ?? [])];
  if (!paths.length) return;
  const more = paths.length > 5 ? " 외 " + (paths.length - 5) + "개" : "";
  return (
    "Claude Code가 이 파일을 읽을 수 있습니다. " +
    paths
      .slice(0, 5)
      .map((path) => shown(path))
      .join(", ") +
    more
  );
}

export type QuoteSource =
  /**
   * `task`: the file was seen in the folder of that task. With neither lines nor a task it is a file that was put in,
   * and `path` is only its name.
   */
  | { kind: "file"; path: string; from?: number; to?: number; task?: string; view?: string }
  | {
      kind: "diff";
      path: string;
      side: "old" | "new";
      from: number;
      to: number;
      task?: string;
      view?: string;
      prefix?: string;
    }
  | { kind: "turn"; path: string; turn: string; task: string; side?: "old" | "new"; from?: number; to?: number }
  | { kind: "note"; root: string; path: string; from: number; to: number; startColumn?: number; endColumn?: number }
  | { kind: "child"; title: string; number: number }
  | { kind: "reference"; title: string }
  | { kind: "terminal"; title: string }
  | { kind: "log"; title: string };

/** A repository path can lie above the task's work folder. Never try it in another folder. */
export function relativePath(source: Extract<QuoteSource, { kind: "file" | "diff" }>) {
  const { path } = source;
  if (source.kind !== "diff" || !source.prefix) return path;
  return path.startsWith(source.prefix + "/") ? path.slice(source.prefix.length + 1) : undefined;
}

export function sameFile(a: QuoteSource, b: QuoteSource): boolean {
  if (a.kind === "note" && b.kind === "note") return a.path === b.path && a.root === b.root;
  if ((a.kind === "file" || a.kind === "diff") && (b.kind === "file" || b.kind === "diff")) {
    if (!canChange(a) || !canChange(b)) return false;
    return a.task === b.task && a.view === b.view && !!relativePath(a) && relativePath(a) === relativePath(b);
  }
  return false;
}
export interface Quote {
  id: string;
  source: QuoteSource;
  /** A selected reference is re-read from its original project and revision. Its only copy of the excerpt is text. */
  reference?: Omit<ContextSource, "excerpt">;
  /** The masked text. */
  text: string;
  /** The places in it that were masked. */
  masked: number;
  /** `hashOf` the original lines, only when they can be read again and nothing was masked. */
  hash?: string;
  /** What the user says about it. */
  note: string;
  /** A delayed send only clears the comment that went out. */
  edit?: string;
  atMs: number;
  /** `unknown`: the lines can change, but there is no safe comparison with the original. */
  changed?: "changed" | "gone" | "unknown";
}

export function referenceFields({ excerpt, ...metadata }: ContextSource) {
  const reference = metadata.masked ? { ...metadata, revision: "unknown" } : metadata;
  const scope = reference.projectId ? ` · 프로젝트 ${shown(reference.projectId)}` : "";
  const source = { kind: "reference" as const, title: nameOf({ ...reference, excerpt }) + scope };
  return { reference, source, text: excerpt, masked: reference.masked ?? 0 };
}

const lines = (from: number, to = from) => (from === to ? `${from}줄` : `${from}–${to}줄`);

/** Where a quote is from, in one line. Others gave the names, so what is hidden in them is shown by its number. */
export function sourceText(source: QuoteSource): string {
  switch (source.kind) {
    case "file": {
      const { path, from, to } = source;
      return from === undefined ? shown(path) : `${shown(path)} ${lines(from, to)}`;
    }
    case "diff":
      return `${shown(source.path)} ${lines(source.from, source.to)}(변경 ${source.side === "old" ? "전" : "뒤"})`;
    case "turn":
      return `${shown(source.path)}${source.from === undefined ? "" : " " + lines(source.from, source.to)}(도구가 알린 편집${source.side ? (source.side === "old" ? " 전" : " 뒤") : ""})`;
    case "note":
      return `노트 ${shown(source.path)} ${lines(source.from, source.to)}`;
    case "child":
      return "맡긴 작업 ‘" + shown(source.title) + "’의 답";
    case "reference":
      return shown(source.title);
    case "terminal":
      return `터미널 ${shown(source.title)}`;
    case "log":
      return `로그 ${shown(source.title)}`;
  }
}

/** Whether the lines of a source can be read again and may be others then. */
export function canChange(source: QuoteSource): boolean {
  if (source.kind === "file") return source.from !== undefined;
  return source.kind === "note" || (source.kind === "diff" && source.side === "new");
}

function quoted(source: QuoteSource, text: string) {
  const label = showControls("title" in source ? source.title : source.path);
  const visible = "title" in source ? { ...source, title: label.text } : { ...source, path: label.text };
  return { where: sourceText(visible), body: fenced(text, label.names) };
}

/** The one text that is sent: what the user wrote, then each quote with what the user says about it. */
export function instructionOf(text: string, quotes: Quote[], confirmed: boolean | "terminal" = false): string {
  if (!quotes.length) return text;
  const status = (changed: Quote["changed"]) => {
    if (!confirmed || !changed) return "";
    if (confirmed === "terminal" && changed !== "changed") return " (인용한 때의 내용. 지금 내용과 견주지 못했음)";
    return " (인용한 때의 내용. 지금은 바뀌었음)";
  };
  const parts: string[] = [];
  const refs: ContextSource[] = [];
  const comments: string[] = [];
  const flush = () => {
    if (!refs.length) return;
    parts.push(formatInstruction("", { kind: "new", sources: refs }), ...comments);
    refs.length = 0;
    comments.length = 0;
  };
  quotes.forEach(({ source, text, note, changed, reference }, at) => {
    if (reference) {
      // The annotation is for display in the outgoing block. Keep the original lookup key unchanged.
      const notice = confirmed && changed ? statusForReference(changed) : "";
      refs.push({ ...reference, target: reference.target + notice, excerpt: text });
      if (note.trim()) comments.push(`[참고 ${refs.length} 의견] ${note.trim()}`);
      return;
    }
    flush();
    const { where, body } = quoted(source, text);
    parts.push([`[인용 ${at + 1}] ${where}${status(changed)}`, body, note.trim()].filter(Boolean).join("\n"));
  });
  flush();
  return [text.trimEnd(), ...parts].filter(Boolean).join("\n\n");
}

function statusForReference(changed: Quote["changed"]) {
  return changed === "changed" ? " (저장된 인용 · 원본 변경됨)" : " (저장된 인용 · 원본 확인 불가)";
}

/** Quotes alone say nothing: a word of the user goes with them. */
export const canSend = (text: string, quotes: Quote[]): boolean =>
  !!text.trim() || quotes.some(({ note }) => note.trim());

export const bytesOf = (text: string, quotes: Quote[]): number =>
  new TextEncoder().encode(instructionOf(text, quotes)).length;

/** A quote as text, for the draft of a task in a terminal. */
export function terminalText(source: QuoteSource, text: string): string {
  if ("from" in source && source.from !== undefined) {
    const { path, from, to = from } = source;
    const side = source.kind === "diff" || source.kind === "turn" ? (source.side ?? "new") : "new";
    return quoteForPrompt(path, { side, from, to, text }, shown);
  }
  const { where, body } = quoted(source, text);
  return `${where}:\n${body}\n`;
}

/** The SHA-256 of a text, in hexadecimal digits. */
export async function hashOf(text: string): Promise<string> {
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
}
