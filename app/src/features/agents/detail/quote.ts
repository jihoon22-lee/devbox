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

const c0 =
  "NUL SOH STX ETX EOT ENQ ACK BEL BS HT LF VT FF CR SO SI DLE DC1 DC2 DC3 DC4 NAK SYN ETB CAN EM SUB ESC FS GS RS US".split(
    " ",
  );

function sign(name: string) {
  if (name.startsWith("<")) return name;
  return String.fromCharCode(name === "DEL" ? 0x2421 : 0x2400 + c0.indexOf(name));
}

export function showControls(text: string): { text: string; names: string[] } {
  const names = new Set<string>();
  const visible = text.replace(/[^\P{Cc}\t\n\r]/gu, (char) => {
    const code = char.charCodeAt(0);
    const name = c0[code] ?? (code === 127 ? "DEL" : `<U+00${code.toString(16).toUpperCase()}>`);
    names.add(name);
    return sign(name);
  });
  return { text: visible, names: [...names] };
}

/** `text` in a fence that is longer than any in it. */
export function fenced(raw: string, pathNames: string[] = []): string {
  const { text, names } = showControls(raw);
  const all = [...new Set([...pathNames, ...names])];
  const labels = all.slice(0, 5).map((name) => (name.startsWith("<") ? name : `${sign(name)} ${name}`));
  const notice = all.length
    ? "\n제어 문자는 보이는 글자로 바꿔 적었습니다: " + labels.join(", ") + (all.length > 5 ? " 등" : "")
    : "";
  let longest = 2;
  for (const [run] of text.matchAll(/`+/g)) longest = Math.max(longest, run.length);
  const fence = "`".repeat(longest + 1);
  return `${fence}\n${text}\n${fence}${notice}`;
}
export function quoteForPrompt(rawPath: string, range: DiffRange, display = (path: string) => path) {
  const { text, names } = showControls(rawPath);
  const path = display(text);
  const where = range.from === range.to ? `L${range.from}` : `L${range.from}-${range.to}`;
  const which = range.side === "old" ? " (변경 전)" : "";
  const pathFence = "`".repeat(Math.max(1, ...Array.from(path.matchAll(/`+/g), (match) => match[0].length + 1)));
  return `${pathFence}${path}${pathFence} ${where}${which}:\n${fenced(range.text, names)}\n`;
}
