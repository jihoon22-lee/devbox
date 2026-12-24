// What to show of the end of an answer that is still being written. The stored text never changes.
const MARKS_ONLY = /^(?:-{1,3}|={1,3}|\*{1,3}|\+|`{1,3}|~{1,3}|\d{1,9}[.)]|#{1,6}|>)$/;
const DELIMITER_CHARS = /^[ \t\r:|-]*$/;
const FENCE = /^(?:[ \t>]|[-+*] |\d{1,9}[.)] )*(?:```|~~~)/;

const piped = (line: string | undefined) => line?.trimStart().startsWith("|") ?? false;

const delimiter = (line: string) => DELIMITER_CHARS.test(line) && line.includes("-");

export function hold(text: string): string {
  let from = text.length;
  for (let lines = 0; lines < 3 && from > 0; lines++)
    from = from > 1 ? text.lastIndexOf("\n", from - (lines ? 2 : 1)) + 1 : 0;
  const tail = text.slice(from).split("\n");
  let last = tail.pop() ?? "";
  if (MARKS_ONLY.test(last.trim()) || piped(last)) last = "";
  // The head of a table waits until its delimiter line has ended.
  const head = tail.at(-1);
  if (piped(head) && !piped(tail.at(-2)) && !delimiter(head as string) && (last === "" || piped(last))) {
    tail.pop();
    last = "";
  }
  return text.slice(0, from) + tail.map((line) => `${line}\n`).join("") + close(link(last));
}

/** `[name](half an address` shows as `name`. */
function link(line: string): string {
  const middle = line.lastIndexOf("](");
  if (middle < 0 || line.indexOf(")", middle) >= 0) return line;
  const open = line.lastIndexOf("[", middle);
  if (open < 0 || line.lastIndexOf("]", middle - 1) > open) return line;
  const start = line[open - 1] === "!" ? open - 1 : open;
  return line.slice(0, start) + line.slice(open + 1, middle);
}

function close(line: string): string {
  if (FENCE.test(line)) return line;
  if (line.split("`").length % 2 === 0) return line.endsWith("`") ? line.slice(0, -1) : `${line}\``;
  if (line.replace(/`[^`]*`/g, "").split("**").length % 2 === 0)
    return line.endsWith("**") ? line.slice(0, -2) : `${line}**`;
  return line;
}
