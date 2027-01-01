// Recognize a complete, unambiguous block. The catalog and JSON parser load only after a click.
const payload = (raw: string) =>
  raw.trim() && raw.length <= 120000 && new TextEncoder().encode(raw).length <= 120000 ? raw : null;

export function surfaceSource(text: string): string | null {
  if (text.length > 256000) return null;
  const bare = /^\s*(?:\[\s*)?\{\s*"/.test(text) && text.includes('"createSurface"');
  if (!/a2ui/i.test(text)) return bare ? payload(text) : null;
  let fence = "";
  let first = -1;
  let match: string | null = null;
  const lines = text.split(/\r\n?|\n/);
  for (const [i, line] of lines.entries()) {
    const marker = /^ {0,3}(\x60{3,}|~{3,})(.*)$/.exec(line);
    if (!marker) continue;
    const run = marker[1]!;
    const tag = marker[2]!.trim();
    if (fence) {
      if (run[0] !== fence[0] || run.length < fence.length || tag) continue;
      if (first !== -1) {
        match = payload(lines.slice(first, i).join("\n"));
        if (match === null) return null;
      }
      first = -1;
      fence = "";
    } else {
      fence = run;
      if (tag.toLowerCase() === "a2ui") {
        if (match !== null) return null;
        first = i + 1;
      }
    }
  }
  if (first >= 0) return null;
  return match ?? (bare && !fence ? payload(text) : null);
}
