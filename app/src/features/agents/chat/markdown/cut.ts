// Splits an answer before it is parsed, so that one huge block never has to be parsed again as it grows.
// The lines are read the way `@lezer/markdown` reads them: the pieces must give the blocks of the whole text.

export type Piece =
  | { kind: "markdown"; from: number; to: number }
  | { kind: "code"; from: number; to: number; info: string; body: number; bodyEnd: number; closed: boolean }
  | { kind: "rows"; from: number; to: number; count: number }
  | { kind: "plain"; from: number; to: number };

export interface Cut {
  readonly text: string;
  readonly pieces: readonly Piece[];
}

const HEAD = 4096;
const ROWS = 200;
const RUN_LENGTH = 32 * 1024;
const RUN_MARKS = 2000;
const NESTING = 32;

interface Fence {
  mark: string;
  length: number;
}

interface State {
  done: Piece[];
  segment: { kind: "markdown" | "rows" | "plain"; from: number; count: number };
  /** A fence at the first character: a piece of its own. */
  code: (Fence & { from: number; body: number; info: string }) | null;
  /** Any other fence. It stays in the Markdown, but no line inside it starts anything. */
  fence: (Fence & { base: number; quote: number }) | null;
  /** The open paragraph, table or quoted paragraph. A table cannot interrupt one that began with a pipe. */
  leaf: { pipe: boolean; quote: number; reference: boolean } | null;
  table: { piped: boolean; rows: number; whole: boolean } | null;
  /** The line before, if a delimiter line would make it the head of a table. */
  header: { from: number; cells: number } | null;
  /**
   * The content column of the outermost open list item, 0 outside a list. An item that began empty ends at a blank
   * line while `bare` is 1 (nothing in it yet) or 2 (its first block is open).
   */
  list: { width: number; bare: number };
  /** The kinds of list that are open, also inside a quote: they let an empty or a later item interrupt. */
  open: { bullet: boolean; ordered: boolean };
  run: { from: number; marks: number } | null;
}

const noList = { width: 0, bare: 0 };
const noKinds = { bullet: false, ordered: false };
const committed = new WeakMap<Cut, { state: State; at: number }>();

const start = (): State => ({
  done: [],
  segment: { kind: "markdown", from: 0, count: 0 },
  code: null,
  fence: null,
  leaf: null,
  table: null,
  header: null,
  list: noList,
  open: noKinds,
  run: null,
});

const copy = (state: State): State => ({
  ...state,
  done: state.done.slice(),
  segment: { ...state.segment },
  table: state.table && { ...state.table },
  list: { ...state.list },
  run: state.run && { ...state.run },
});

const FENCE = /^(?:(`{3,})[^`]*|(~{3,}).*)$/s;
const HEADING = /^#{1,6}(?:[ \t\r]|$)/;
const RULE = /^([-*_])(?:[ \t\r]*\1){2,}[ \t\r]*$/;
const UNDERLINE = /^(?:-+|=+)[ \t\r]*$/;
const ITEM = /^(?:[-+*]|(\d{1,9})[.)])(?=[ \t\r]|$)/;
// A link definition that is whole on its line: only a title can still belong to it.
const DEFINITION = /^\[(?:[^\]\\]|\\.)*\]:[ \t]*(?:<[^>]*>|[^\s<]\S*)(?:[ \t]+(?:"[^"]*"|'[^']*'|\([^)]*\)))?[ \t\r]*$/;
const DELIMITER = /^\|?(\s*:?-+:?\s*\|)+(\s*:?-+:?\s*)?$/;

/** The column after the spaces and tabs at `at`, and where they end. */
function blanks(line: string, at: number, column: number): [number, number] {
  for (; at < line.length; at++) {
    const code = line.charCodeAt(at);
    if (code === 9) column += 4 - (column % 4);
    else if (code === 32 || code === 13) column++;
    else break;
  }
  return [at, column];
}

/** The quote and list marks before the content of a line. */
function marks(line: string) {
  let [at, column] = blanks(line, 0, 0);
  const indent = column;
  let quote = 0;
  let item: { width: number; bare: boolean } | null = null;
  let bullet = false;
  let ordered = false;
  let count = 0;
  // Five columns or more after a list mark begin indented code, not text.
  let code = false;
  while (count <= NESTING) {
    const rest = line.slice(at, at + 12);
    if (rest.startsWith(">")) {
      if (!item) quote++;
      [at, column] = blanks(line, at + 1, column + 1);
    } else {
      const found = ITEM.exec(rest);
      if (!found) break;
      const end = column + found[0].length;
      if (found[1] === undefined) bullet = true;
      else ordered = true;
      [at, column] = blanks(line, at + found[0].length, end);
      code ||= column >= end + 5 && at < line.length;
      // As the grammar counts it: far content or none leaves the item one column after its mark.
      if (!count) {
        const width = column >= end + 5 || at === line.length ? end + 1 : column;
        // An ordered item counts as begun empty only when one column follows its mark.
        item = { width, bare: at === line.length && (found[1] === undefined || width === line.length) };
      }
    }
    count++;
  }
  const rule = RULE.test(line.trimStart());
  return {
    code: code && !rule,
    indent,
    quote,
    item: rule ? null : item,
    bullet: bullet && !rule,
    ordered: ordered && !rule,
    count,
    rest: line.slice(at),
    quoted: quote ? line.slice(line.indexOf(">")) : "",
  };
}

function fenceOf(rest: string): (Fence & { info: string }) | null {
  const found = FENCE.exec(rest);
  if (!found) return null;
  const run = (found[1] ?? found[2]) as string;
  return { mark: run.charAt(0), length: run.length, info: rest.slice(run.length).trim() };
}

function closes(fence: Fence, rest: string): boolean {
  let at = 0;
  while (rest[at] === fence.mark) at++;
  return at >= fence.length && blanks(rest, at, 0)[0] === rest.length;
}

function hasPipe(line: string): boolean {
  for (let at = 0; at < line.length; at++) {
    if (line[at] === "|") return true;
    if (line[at] === "\\") at++;
  }
  return false;
}

/** How many cells the grammar finds in a row. */
function cells(line: string): number {
  let count = 0;
  let first = true;
  let cell = false;
  let escaped = false;
  for (let at = 0; at < line.length; at++) {
    const code = line.charCodeAt(at);
    if (code === 124 && !escaped) {
      if (!first || cell) count++;
      first = false;
      cell = false;
    } else if (escaped || (code !== 32 && code !== 9)) cell = true;
    escaped = !escaped && code === 92;
  }
  return cell ? count + 1 : count;
}

function markCount(text: string, from: number, to: number): number {
  let count = 0;
  for (let at = from; at < to; at++) {
    const code = text.charCodeAt(at);
    if (code === 42 || code === 95 || code === 91 || code === 33 || code === 126) count++;
  }
  return count;
}

/** Ends the piece that is being read at `at` and starts another one there. */
function segment(state: State, kind: State["segment"]["kind"], at: number) {
  const { segment } = state;
  if (at > segment.from) {
    const { from } = segment;
    state.done.push(
      segment.kind === "rows"
        ? { kind: "rows", from, to: at, count: segment.count }
        : { kind: segment.kind, from, to: at },
    );
  }
  state.segment = { kind, from: at, count: 0 };
}

/** A blank line or a new block: whatever was open ends before `at`. */
function close(state: State, at: number) {
  state.leaf = null;
  state.table = null;
  state.run = null;
  if (state.segment.kind !== "markdown") segment(state, "markdown", at);
}

/** Adds a line to the run of inline text, which turns into plain text when it is too much to parse. */
function run(state: State, text: string, from: number, to: number, fresh: boolean, deep = false) {
  if (fresh || !state.run) {
    if (state.segment.kind === "plain") segment(state, "markdown", from);
    state.run = { from, marks: 0 };
  }
  state.run.marks += markCount(text, from, to);
  if (state.segment.kind === "plain") return;
  if (deep || to - state.run.from > RUN_LENGTH || state.run.marks > RUN_MARKS) {
    segment(state, "plain", state.run.from);
    if (state.table) state.table.whole = false;
  }
}

/** One line, from `from` to its newline or the end of the text at `to`. */
function read(state: State, text: string, from: number, to: number) {
  const next = Math.min(to + 1, text.length);
  const line = text.slice(from, Math.min(to, from + HEAD));
  let at = from;
  while (at < to && (text[at] === " " || text[at] === "\t" || text[at] === "\r")) at++;
  const blank = at === to;
  const header = state.header;
  state.header = null;

  const { code } = state;
  if (code) {
    const [first, column] = blanks(line, 0, 0);
    if (column < 4 && closes(code, text.slice(from + first, to))) {
      const bodyEnd = Math.max(code.body, from - 1);
      state.done.push({
        kind: "code",
        from: code.from,
        to: next,
        info: code.info,
        body: code.body,
        bodyEnd,
        closed: true,
      });
      state.code = null;
      state.segment = { kind: "markdown", from: next, count: 0 };
    }
    return;
  }

  const found = marks(line);
  const { fence } = state;
  if (fence) {
    const inside = fence.quote
      ? found.quote >= fence.quote
      : (blank && !(fence.base && state.list.bare)) || (!blank && found.indent >= fence.base);
    if (inside) {
      let body = line;
      for (let depth = 0; depth < fence.quote; depth++) body = body.slice(body.indexOf(">") + 1);
      const [first, column] = blanks(body, 0, 0);
      if (column - fence.base < 4 && closes(fence, body.slice(first))) {
        state.fence = null;
        state.list.bare = 0;
      }
      return;
    }
    state.fence = null;
  }

  if (blank) {
    close(state, from);
    if (state.list.bare) {
      state.list = noList;
      state.open = noKinds;
    }
    return;
  }

  const { list, leaf } = state;
  const nested = list.width > 0 && found.indent >= list.width;
  const indent = nested ? found.indent - list.width : found.indent;
  const lazy = (list.width > 0 && !nested) || (leaf !== null && found.quote < leaf.quote);
  const trimmed = line.slice(blanks(line, 0, 0)[0]);
  // A line inside a quote is judged by what follows the quote marks.
  const body = found.quote ? found.quoted.replace(/^(?:>[ \t]?)+/, "").trimStart() : trimmed;

  if (leaf && found.quote <= leaf.quote && !(leaf.reference && !/^["'(]/.test(body))) {
    if (found.quote && !body) {
      close(state, from);
      // A quote left of the item's content has ended the list.
      if (found.indent < list.width) state.list = noList;
      return;
    }
    if (indent < 4 && UNDERLINE.test(body) && found.quote === leaf.quote && !lazy) {
      run(state, text, from, to, false);
      state.leaf = null;
      state.table = null;
      state.list.bare = 0;
      return;
    }
    const item = ITEM.exec(body);
    const content = item !== null && body.slice(item[0].length).trim() !== "";
    const interrupts =
      indent < 4 &&
      (HEADING.test(body) ||
        fenceOf(body) !== null ||
        RULE.test(body) ||
        (item !== null &&
          (item[1] === undefined ? state.open.bullet || content : state.open.ordered || (content && item[1] === "1"))));
    if (!interrupts) {
      const { table } = state;
      if (leaf.reference) state.leaf = { ...leaf, reference: false };
      if (table) {
        if (table.piped && text[from] !== "|") {
          table.whole = false;
          if (state.segment.kind === "rows") segment(state, "markdown", from);
        } else if (table.whole) {
          table.rows++;
          if (table.rows === ROWS + 1) segment(state, "rows", from);
          if (state.segment.kind === "rows") state.segment.count++;
        }
        run(state, text, from, to, true);
      } else if (header && /^[-:|]/.test(trimmed) && DELIMITER.test(trimmed) && cells(trimmed) === header.cells) {
        state.table = { piped: text[header.from] === "|", rows: 0, whole: true };
        state.leaf = { pipe: true, quote: 0, reference: false };
        // The head stands at the first column, so every list has ended.
        state.list = noList;
        state.open = noKinds;
        run(state, text, from, to, true);
      } else {
        run(state, text, from, to, false);
        if (!leaf.pipe && !found.quote && at === from && !item && hasPipe(line))
          state.header = { from, cells: cells(line) };
      }
      return;
    }
  }

  const quoted = Boolean(found.quote && leaf?.quote);
  close(state, from);
  const isItem = found.item !== null && !found.quote && indent < 4;
  if (isItem && found.item && !nested) {
    state.list = { width: found.item.width, bare: found.item.bare ? 1 : 0 };
  } else if (nested) {
    state.list.bare = state.list.bare === 1 ? 2 : isItem ? state.list.bare : 0;
  } else {
    state.list = noList;
  }
  // Outside the outermost item the lists before have ended, unless the line stays in their quote.
  if (!nested && !(quoted && (found.bullet || found.ordered))) state.open = noKinds;
  // Indented code: no text to parse and no paragraph to go on with.
  if (!isItem && indent >= 4) return;
  if (indent < 4)
    state.open = { bullet: state.open.bullet || found.bullet, ordered: state.open.ordered || found.ordered };

  const opened = indent < 4 || isItem ? fenceOf(found.item || found.quote ? found.rest : trimmed) : null;
  if (opened) {
    if (at === from && trimmed[0] === opened.mark) {
      segment(state, "markdown", from);
      state.code = { from, body: next, mark: opened.mark, length: opened.length, info: opened.info };
    } else {
      const base = !found.quote && (isItem || nested) ? state.list.width : 0;
      state.fence = { mark: opened.mark, length: opened.length, base, quote: found.quote };
    }
    return;
  }

  run(state, text, from, to, true, found.count > NESTING);
  if (found.code || !found.rest || HEADING.test(found.rest) || RULE.test(found.quote ? found.rest : trimmed)) return;
  const reference = DEFINITION.test(found.rest);
  state.leaf = { pipe: hasPipe(found.rest), quote: found.quote, reference };
  if (at === from && !found.count && !trimmed.startsWith("<") && !HEADING.test(line) && hasPipe(line)) {
    state.header = { from, cells: cells(line) };
  }
}

const same = (a: Piece, b: Piece) => {
  const other = b as unknown as Record<string, unknown>;
  return Object.entries(a).every(([key, value]) => other[key] === value);
};

/** What the grammar reads of a piece. The newline before the next piece is not an empty line of it. */
export const source = (text: string, { from, to }: Piece) =>
  text.slice(from, to < text.length && text[to - 1] === "\n" ? to - 1 : to);

export function cut(text: string, before?: Cut): Cut {
  const old = before && text.startsWith(before.text) ? before : undefined;
  const resume = old && committed.get(old);
  let state = resume ? copy(resume.state) : start();
  let at = resume ? resume.at : 0;
  for (let end = text.indexOf("\n", at); end >= 0; end = text.indexOf("\n", at)) {
    read(state, text, at, end);
    at = end + 1;
  }
  const kept = { state, at };
  // The last line may still change its meaning, so it is read on a copy.
  state = copy(state);
  if (at < text.length) read(state, text, at, text.length);

  const { code } = state;
  if (code) {
    const end = text.endsWith("\n") ? text.length - 1 : text.length;
    const bodyEnd = Math.max(code.body, end);
    state.done.push({
      kind: "code",
      from: code.from,
      to: text.length,
      info: code.info,
      body: code.body,
      bodyEnd,
      closed: false,
    });
  } else segment(state, "markdown", text.length);
  const pieces = state.done.map((piece, index) => {
    const known = old?.pieces[index];
    return known && same(piece, known) ? known : piece;
  });
  const result = { text, pieces };
  committed.set(result, kept);
  return result;
}
