import type { CSSProperties } from "react";
import type { LogLine, LogSource } from "../../rpc/gen/rpc";
import type { LogRow } from "./logState";

export interface AnsiSpan {
  text: string;
  style: CSSProperties;
}
/** The classic 16-colour table: 256-colour indexes 0–15, and a basic foreground on an explicit background. */
const COLORS = [
  "#000000",
  "#cd3131",
  "#0dbc79",
  "#e5e510",
  "#2472c8",
  "#bc3fbc",
  "#11a8cd",
  "#e5e5e5",
  "#666666",
  "#f14c4c",
  "#23d18b",
  "#f5f543",
  "#3b8eea",
  "#d670d6",
  "#29b8db",
  "#ffffff",
];
const BASIC = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
/** The token names of the 16 basic colours in SGR order: 30–37 (40–47), then 90–97 (100–107). */
const NAMES = [...BASIC, ...BASIC.map((name) => `bright-${name}`)];
/** The SGR state so far. A basic foreground stays an index (0–15): its colour depends on the final background. */
type SgrStyle = Omit<CSSProperties, "color"> & { color?: number | string };
function color256(code: number): string | undefined {
  if (!Number.isInteger(code) || code < 0 || code > 255) return;
  if (code < 16) return COLORS[code];
  if (code >= 232)
    return `rgb(${Array(3)
      .fill(8 + (code - 232) * 10)
      .join(", ")})`;
  const n = code - 16;
  const levels = [0, 95, 135, 175, 215, 255];
  return `rgb(${[levels[Math.floor(n / 36)], levels[Math.floor(n / 6) % 6], levels[n % 6]].join(", ")})`;
}
function sgr(style: SgrStyle, values: number[]): SgrStyle {
  let next = { ...style };
  for (let i = 0; i < values.length; i++) {
    const code = values[i]!;
    if (code === 0) next = {};
    else if (code === 1) next.fontWeight = "bold";
    else if (code === 22) delete next.fontWeight;
    else if (code === 4) next.textDecoration = "underline";
    else if (code === 24) delete next.textDecoration;
    else if (code === 39) delete next.color;
    else if (code === 49) delete next.backgroundColor;
    else if (code >= 30 && code <= 37) next.color = code - 30;
    else if (code >= 90 && code <= 97) next.color = code - 90 + 8;
    else if (code >= 40 && code <= 47) next.backgroundColor = `var(--log-ansi-bg-${NAMES[code - 40]})`;
    else if (code >= 100 && code <= 107) next.backgroundColor = `var(--log-ansi-bg-${NAMES[code - 100 + 8]})`;
    else if (code === 38 || code === 48) {
      let color: string | undefined;
      const mode = values[++i];
      if (mode === 5) color = color256(values[++i]!);
      else if (mode === 2) {
        const rgb = values.slice(i + 1, i + 4);
        i += 3;
        if (rgb.length === 3 && rgb.every((n) => Number.isInteger(n) && n >= 0 && n <= 255)) {
          color = `rgb(${rgb.join(", ")})`;
        }
      }
      if (color) next[code === 38 ? "color" : "backgroundColor"] = color;
    }
  }
  return next;
}
/**
 * A span's style from its final SGR state. A basic foreground takes the log's theme token, readable on
 * the log background. On an explicit background (40–47, 100–107, 48) it keeps the classic colour paired
 * with that background, such as a badge's white on red.
 */
function spanStyle({ color, ...style }: SgrStyle): CSSProperties {
  if (typeof color !== "number") return color === undefined ? style : { ...style, color };
  return { ...style, color: style.backgroundColor ? COLORS[color] : `var(--log-ansi-${NAMES[color]})` };
}

/**
 * Walks terminal output and skips each escape sequence whole: a CSI (ESC [ or 0x9b) up to its
 * final byte, a string sequence (OSC, DCS, SOS, PM, APC) up to BEL or ST, and any other ESC
 * sequence. `unit` gets every other UTF-16 unit, and `sgr` the values of each SGR sequence.
 */
function walkAnsi(text: string, unit: (character: string, code: number) => void, sgr?: (values: number[]) => void) {
  for (let i = 0; i < text.length; ) {
    const code = text.charCodeAt(i);
    const escaped = code === 27;
    const next = escaped ? text.charCodeAt(i + 1) : code;
    if ((escaped && next === 91) || code === 155) {
      const start = i + (escaped ? 2 : 1);
      i = start;
      while (i < text.length && !(text.charCodeAt(i) >= 64 && text.charCodeAt(i) <= 126)) i++;
      if (text[i] === "m" && /^[\d;]*$/.test(text.slice(start, i))) sgr?.(text.slice(start, i).split(";").map(Number));
      i++;
    } else if ((escaped && [93, 80, 88, 94, 95].includes(next)) || [144, 152, 157, 158, 159].includes(code)) {
      i += escaped ? 2 : 1;
      while (i < text.length && ![7, 156].includes(text.charCodeAt(i)) && !(text[i] === "\x1b" && text[i + 1] === "\\"))
        i++;
      i += text[i] === "\x1b" ? 2 : 1;
    } else if (escaped) {
      i++;
      while (i < text.length && text.charCodeAt(i) >= 32 && text.charCodeAt(i) <= 47) i++;
      // The final character, whole: one outside the BMP is two UTF-16 units.
      i += (text.codePointAt(i) ?? 0) > 0xffff ? 2 : 1;
    } else {
      unit(text[i]!, code);
      i++;
    }
  }
}
/** A control code (C0, DEL or C1), which a terminal acts on instead of showing. */
const isControl = (code: number) => code < 32 || (code >= 127 && code <= 159);

/** SGR is the only executable terminal sequence retained, as ordinary React styles. */
export function ansiToSpans(text: string): AnsiSpan[] {
  const spans: AnsiSpan[] = [];
  let style: SgrStyle = {};
  let plain = "";
  const flush = () => {
    if (plain) spans.push({ text: plain, style: spanStyle(style) });
    plain = "";
  };
  walkAnsi(
    text,
    (character, code) => {
      if (code === 9 || !isControl(code)) plain += character;
    },
    (values) => {
      flush();
      style = sgr(style, values);
    },
  );
  flush();
  return spans;
}

/**
 * Terminal output as plain text to pass on, for example to an agent's terminal: escape sequences
 * go whole, tab and line feed stay, and every other control code becomes "�", so none acts there.
 */
export function ansiToText(text: string): string {
  let plain = "";
  walkAnsi(text, (character, code) => {
    plain += code === 9 || code === 10 || !isControl(code) ? character : "�";
  });
  return plain;
}

export function followState(
  follow: boolean,
  event: { type: "follow" | "newLines" } | { type: "userScrolled"; atBottom: boolean },
): boolean {
  return event.type === "follow" ? true : event.type === "userScrolled" ? event.atBottom : follow;
}
export function sourceKey(source: LogSource): string {
  return `${source.kind}:${source.kind === "run" ? source.runId : source.kind === "file" ? source.path : source.id}`;
}
function isSource(value: unknown): value is LogSource {
  if (!value || typeof value !== "object") return false;
  return (
    ("kind" in value && value.kind === "run" && "runId" in value && typeof value.runId === "string") ||
    ("kind" in value && value.kind === "file" && "path" in value && typeof value.path === "string") ||
    ("kind" in value && value.kind === "container" && "id" in value && typeof value.id === "string")
  );
}
const MAX_RECORD_LENGTH = 20 * 1024 * 1024;
const MAX_LOG_LINES = 10_000;
const MAX_LOG_LENGTH = 4 * 1024 * 1024;
export const LOG_GAP = "탭이 숨어 있던 동안의 줄은 빠졌습니다";
const logLength = (line: LogRow) =>
  "gap" in line ? LOG_GAP.length : line.text.length + line.ts.length + sourceKey(line.src).length;

/** NDJSON records may span many transport frames, including a split UTF-8 character. */
export class LogDecoder {
  private decoder = new TextDecoder("utf-8", { fatal: true });
  private pending = "";
  push(bytes: Uint8Array): LogLine[] {
    const lines: LogLine[] = [];
    this.read(bytes, (line) => lines.push(line));
    return lines;
  }
  read(bytes: Uint8Array, accept: (line: LogLine) => void): number {
    let count = 0;
    let start = 0;
    // LF cannot occur inside a UTF-8 character. Scan only new bytes and commit
    // each complete record before decoding any malformed suffix in the frame.
    while (start < bytes.length) {
      const lf = bytes.indexOf(10, start);
      const end = lf < 0 ? bytes.length : lf + 1;
      const chunk = start === 0 && end === bytes.length ? bytes : bytes.subarray(start, end);
      this.pending += this.decoder.decode(chunk, { stream: true });
      if (this.pending.length > MAX_RECORD_LENGTH + (lf < 0 ? 0 : 1))
        throw new Error("로그 줄이 표시 한도를 초과했습니다.");
      if (lf < 0) break;
      const value: unknown = JSON.parse(this.pending);
      this.pending = "";
      if (
        !value ||
        typeof value !== "object" ||
        !("src" in value) ||
        !isSource(value.src) ||
        !("ts" in value) ||
        typeof value.ts !== "string" ||
        !("stream" in value) ||
        typeof value.stream !== "string" ||
        !["stdout", "stderr", "system"].includes(value.stream) ||
        !("text" in value) ||
        typeof value.text !== "string"
      )
        throw new Error("로그 형식을 읽을 수 없습니다.");
      accept(value as LogLine);
      count++;
      start = end;
    }
    return count;
  }
  finish(): void {
    this.pending += this.decoder.decode();
    if (this.pending.length) throw new Error("로그 줄을 끝까지 받지 못했습니다.");
  }
}

/** Each row enters and leaves the ring at most once. Only published views copy the retained references. */
export class LiveLogBuffer<Gap extends { gap: true } = never> {
  constructor(
    private accept?: (line: LogLine) => boolean,
    kept: (LogLine | Gap)[] = [],
    private onEvict?: (row: LogLine | Gap) => void,
  ) {
    for (const line of kept) this.add(line);
  }
  private decoder = new LogDecoder();
  private rows: ({ line: LogLine | Gap; length: number } | undefined)[] = [];
  private head = 0;
  private count = 0;
  private length = 0;
  private published?: (LogLine | Gap)[];

  push(bytes: Uint8Array): boolean {
    return this.decoder.read(bytes, this.append) > 0;
  }
  finish(): void {
    this.decoder.finish();
  }
  private append = (line: LogLine) => {
    if (!this.accept || this.accept(line)) this.add(line);
  };
  private add(line: LogLine | Gap) {
    this.published = undefined;
    const length = logLength(line);
    while (this.count && (this.count === MAX_LOG_LINES || this.length + length > MAX_LOG_LENGTH)) {
      this.onEvict?.(this.rows[this.head]!.line);
      this.length -= this.rows[this.head]!.length;
      this.rows[this.head] = undefined;
      this.head = (this.head + 1) % MAX_LOG_LINES;
      this.count--;
    }
    if (length > MAX_LOG_LENGTH) return;
    this.rows[(this.head + this.count) % MAX_LOG_LINES] = { line, length };
    this.count++;
    this.length += length;
  }
  /** A confirmed replay can close the last gap, once per subscription. */
  removeGap(gap: Gap) {
    const rows = this.snapshot();
    if (!rows.includes(gap)) return;
    this.rows = [];
    this.head = this.count = this.length = 0;
    this.published = undefined;
    for (const line of rows) if (line !== gap) this.add(line);
  }
  snapshot(): (LogLine | Gap)[] {
    if (!this.published) {
      const lines = new Array<LogLine | Gap>(this.count);
      for (let i = 0; i < this.count; i++) lines[i] = this.rows[(this.head + i) % MAX_LOG_LINES]!.line;
      this.published = lines;
    }
    return this.published;
  }
}
/** Keep chronological order. Only the live stream discards older rows. */
export function retainLogLines<T extends LogRow>(earlier: T[], later: T[], keep: "newest" | "oldest" = "newest"): T[] {
  const all = [...earlier, ...later];
  let length = 0;
  let count = 0;
  while (count < all.length && count < MAX_LOG_LINES) {
    const next = all[keep === "oldest" ? count : all.length - count - 1]!;
    const size = logLength(next);
    if (length + size > MAX_LOG_LENGTH) break;
    length += size;
    count++;
  }
  if (count === all.length) return all;
  return keep === "oldest" ? all.slice(0, count) : all.slice(all.length - count);
}
