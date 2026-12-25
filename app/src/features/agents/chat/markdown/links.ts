// Where an address in an answer leads. The text comes from a tool: what cannot be told apart is not pressable.
export type Target =
  | { kind: "web"; href: string; host: string }
  | { kind: "path"; path: string; line?: number }
  | { kind: "other" };

export type Found = { path: string; line?: number; text: string };

const OTHER: Target = { kind: "other" };
/** `#L12`, `:12`, `:12:3` and the ranges `#L12-L20`, `:12-20`: the first line counts. */
const LINE = /^(?:#L(\d+)(?:-L?\d+)?|:(\d+)(?::\d+)?(?:-\d+)?)/;
const END_LINE = new RegExp(`${LINE.source.slice(1)}$`);
const SCHEME = /^[a-z][a-z0-9+.-]*:/i;

function web(href: string): Target {
  try {
    return { kind: "web", href, host: new URL(href).host };
  } catch {
    return OTHER;
  }
}

/** A `%` that stands for nothing stays as it is. */
function unpercent(text: string): string {
  return text.replace(/(?:%[0-9a-f]{2})+/gi, (run) => {
    try {
      return decodeURIComponent(run);
    } catch {
      return run;
    }
  });
}

export function target(url: string): Target {
  if (/^https?:/i.test(url)) return web(url);
  if (/^www\./i.test(url)) return web(`https://${url}`);
  if (url === "" || url.startsWith("#") || url.startsWith("//")) return OTHER;
  const suffix = END_LINE.exec(url);
  const bare = suffix ? url.slice(0, suffix.index) : url;
  // `a.ts:12` is a file and a line, `javascript:12` is a scheme.
  const scheme = suffix && /[./]/.test(bare) ? SCHEME.test(bare) : SCHEME.test(url);
  if (scheme || (!url.includes("/") && url.includes("@")) || !bare) return OTHER;
  const line = suffix?.[1] ?? suffix?.[2];
  return { kind: "path", path: unpercent(bare), line: line === undefined ? undefined : Number(line) };
}

/**
 * The address as written shows the host that is opened: its authority is that host and nothing else. A user part,
 * an escape or a port makes it something a reader may take for another site.
 */
export function namesHost(literal: string, host: string): boolean {
  return /^(?:https?:\/\/)?([^/\\?#]*)/i.exec(literal)?.[1] === host;
}

const LIMIT = 20_000;
const RUN = /[\p{L}\p{N}_./-]+/gu;
const EXTENSION = /\.[A-Za-z0-9]{1,8}(?![A-Za-z0-9_/]|[.-][A-Za-z0-9_])/g;
const ALONE = /^(?:ts|tsx|js|jsx|rs|py|md|json|toml|yaml|yml|css|html|sh|sql)$/;

/** The length of the path at the start of a run of name characters, 0 if it is none. */
function pathIn(run: string): number {
  // The last extension: what follows it, such as a particle, is not part of the name.
  let end = 0;
  for (const match of run.matchAll(EXTENSION)) end = match.index + match[0].length;
  if (!end) return 0;
  const name = run.slice(0, end);
  const file = name.slice(name.lastIndexOf("/") + 1);
  const dot = file.lastIndexOf(".");
  if (name.includes("/")) return dot > 0 ? end : 0;
  return dot > 0 && ALONE.test(file.slice(dot + 1)) ? end : 0;
}

/** The text with the file paths in it set apart. */
export function paths(text: string): (string | Found)[] {
  if (text.length > LIMIT) return [text];
  const parts: (string | Found)[] = [];
  let done = 0;
  for (const word of text.matchAll(/\S+/g)) {
    if (word[0].includes("://") || word[0].includes("@")) continue;
    for (const run of word[0].matchAll(RUN)) {
      const from = word.index + run.index;
      // The tail of a home or a Windows path is not a path of its own.
      if (from < done || text[from - 1] === "~" || text[from - 1] === "\\") continue;
      const length = pathIn(run[0]);
      if (!length) continue;
      const suffix = LINE.exec(text.slice(from + length, from + length + 32));
      const to = from + length + (suffix?.[0].length ?? 0);
      const line = suffix?.[1] ?? suffix?.[2];
      if (from > done) parts.push(text.slice(done, from));
      parts.push({
        path: text.slice(from, from + length),
        ...(line === undefined ? {} : { line: Number(line) }),
        text: text.slice(from, to),
      });
      done = to;
    }
  }
  if (done < text.length || !parts.length) parts.push(text.slice(done));
  return parts;
}

/** The path, if the whole text is one. */
export function wholePath(text: string): Found | undefined {
  const [first, ...rest] = paths(text);
  return typeof first === "object" && !rest.length && first.text === text ? first : undefined;
}
