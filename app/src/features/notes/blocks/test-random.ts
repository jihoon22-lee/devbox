/** Notes for the tests that try every block of many of them. */
import type { EditorState } from "@codemirror/state";
import { type Unit, unitAt } from "./unit";

/** Always the same numbers for a seed (mulberry32). */
export function dice(seed: number) {
  let state = seed;
  const below = (count: number) => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) % count;
  };
  const pick = <T>(of: readonly T[]): T => of[below(of.length)] as T;
  return { below, pick };
}

/** A top-level block (depth 0) or a list item that was written into a note, by the numbers of its lines. */
export interface Written {
  first: number;
  last: number;
  depth: number;
  /** Whether it is one for everybody who reads the note. The others are left to what the commands make of them. */
  sure: boolean;
}
type Kind = "text" | "heading" | "list" | "quote" | "table" | "code" | "indented" | "rule" | "html" | "footnote";

/** Nothing goes on with these, whatever comes on the next line. */
const CLOSED = /^(?:heading|code|rule)$/;
/** Whether two blocks stay two, with a blank line between them or without one. */
function parted(above: Kind, below: Kind, blank: boolean): boolean {
  if (below === "indented") return blank ? !/^(?:list|footnote|indented)$/.test(above) : CLOSED.test(above);
  const begins = /^(?:heading|code|quote|list)$/.test(below) && above !== "html" && above !== below;
  return blank || CLOSED.test(above) || begins;
}

/** Right below a text a list begins only with a text behind a bullet or a 1. */
const interrupts = (line = "") => /^[ \t]*(?:[-*]|1[.)]) +\S/.test(line);

/** The column behind blanks. */
const reach = (blanks: string) => [...blanks].reduce((at, char) => (char === "\t" ? at + 4 - (at % 4) : at + 1), 0);

/** A note, and what stands in it. Nothing here asks the code that is tested. */
export function randomNote(seed: number): { note: string; written: Written[] } {
  const { below, pick } = dice(seed);
  const word = () =>
    pick(["가나", "문단 글", "**굵은** 글", "끝 `코드`", "[링크](https://e.com)", "😀 이모지"]) + below(100_000);
  // Whether a list may end earlier than it was written: code in it that has no end then holds the rest of the note.
  let torn = false;
  /** `from`: the number of its first line. `text`: the column that the text of the item it is in begins at. */
  const list = (from: number, depth = 1, under = "", text = 0): { found: string[]; items: Written[] } => {
    const found: string[] = [];
    const items: Written[] = [];
    // A list may stand up to two blanks further in than it has to.
    const lead = under + pick(["", "", "", " ", "  "]);
    let kind = pick(["-", "-", "*", "1.", "1.", "1)", "0.", "- [ ]"]);
    const start = pick([1, 1, 1, 2, 8, 9, 98]);
    const [tab, mixed] = [below(5) === 0, below(5) === 0];
    for (let i = 0, count = 1 + below(4); i < count; i++) {
      if (mixed && i) kind = pick(["-", "1.", "- [x]"]);
      const mark = kind.replace("1", String(start + i));
      const column = reach(lead) + (kind.startsWith("-") ? 1 : mark.length) + 1;
      // A tab that ends in front of the text of the item is seldom written.
      const tabbed = tab && (reach(`${lead}\t`) >= column || !below(4));
      const inner = lead + (tabbed ? "\t" : " ".repeat(kind.startsWith("-") ? 2 : mark.length + 1));
      const [first, own, more]: [number, string, Written[]] = [found.length, below(12) ? word() : "", []];
      found.push(`${lead}${mark} ${own}`);
      // Under an item without a text the editor's grammar and the daemon end the list at different lines.
      if (!own && below(4)) {
        items.push({ first: from + first, last: from + first, depth, sure: true });
        continue;
      }
      if (below(7) === 0) found.push(`${pick([inner, ""])}${word()}`);
      if (below(9) === 0) found.push(`${inner}${word()}  `, `${inner}${word()}`);
      if (below(9) === 0) found.push("", `${inner}${word()}`);
      if (below(12) === 0) {
        // The last blanks are a part of the code, those as far in as its text are not.
        const blanks = pick(["", inner, `${inner}   `]);
        found.push(`${inner}\`\`\``, `${inner}${word()}`, blanks, `${inner}  ${word()}`, `${inner}\`\`\``);
      }
      if (below(14) === 0) found.push(`${inner}> ${word()}`, `${inner}> - ${word()}`);
      if (below(16) === 0) found.push(`${inner}| a | b |`, `${inner}|---|---|`, `${inner}| 1 | ${word()} |`);
      if (depth < 4 && below(3) === 0) {
        const nested = list(from + found.length, depth + 1, inner, column);
        const begins = interrupts(nested.found[0]) || found.at(-1)?.endsWith("```");
        if (!begins) {
          for (const item of nested.items) item.sure = false;
          torn ||= nested.found.some((line) => /^\S/.test(line));
        }
        found.push(...nested.found);
        more.push(...nested.items);
      }
      // What is under it begins behind its mark, and less than four blanks further in.
      const far = reach(inner) - column;
      if (found.length > first + 1 && (!own || far < 0 || far > 3)) torn = true;
      items.push({ first: from + first, last: from + found.length - 1, depth, sure: true }, ...more);
      if (below(9) === 0 && i < count - 1) found.push("");
    }
    if (depth > 1 && reach(lead) - text > 3) torn = true;
    return { found, items };
  };
  const block = (from: number) =>
    pick<() => { kind: Kind; found: string[]; items?: Written[] }>([
      () => ({ kind: "text", found: [word()] }),
      () => ({ kind: "text", found: [`${word()}  `, word()] }),
      () => ({ kind: "heading", found: [`${"#".repeat(1 + below(3))} ${word()}`] }),
      () => ({ kind: "list", ...list(from) }),
      () => ({ kind: "list", ...list(from) }),
      () => ({ kind: "list", ...list(from) }),
      () => ({ kind: "quote", found: [`> ${word()}`, `> ${word()}`] }),
      () => ({ kind: "quote", found: [`> [!NOTE] ${word()}`, `> - ${word()}`] }),
      () => ({ kind: "table", found: ["| a | b |", "|---|:-:|", `| 1 | ${word()} |`] }),
      () => ({ kind: "code", found: ["```js", word(), "", "# 아님", "```"] }),
      () => ({ kind: "indented", found: [`    ${word()}`, "", `      ${word()}`] }),
      () => ({ kind: "code", found: ["```devbox-db", "id: a", "```"] }),
      () => ({ kind: "rule", found: ["---"] }),
      // Its first line may go on with a text above it.
      () => ({ kind: "text", found: [word(), "==="] }),
      () => ({ kind: "html", found: ["<div>", word(), "</div>"] }),
      () => ({
        kind: "html",
        found: ["<details>", "", word(), "", "</details>"],
        items: [0, 2, 4].map((at) => ({ first: from + at, last: from + at, depth: 0, sure: true })),
      }),
      () => ({
        kind: "footnote",
        found: [`[^${below(9)}]: ${word()}`, ...pick([[], ["", `    ${word()}`]])],
      }),
      () => ({ kind: "text", found: [`[${word()}]: https://e.com`] }),
    ])();
  const all = below(4) ? [] : ["---", `title: ${word()}`, "tags:", "  - a", "---", ...pick([[], [""]])];
  const written: Written[] = [];
  // The blocks that the next one may still be a part of.
  let open: { kind: Kind; found: string[]; items: Written[] }[] = [];
  for (let i = 0, count = 2 + below(6); i < count; i++) {
    const gap = i ? pick([[""], [""], [""], [], ["", ""], ["  "]]) : [];
    all.push(...gap);
    const from = all.length + 1;
    const { kind, found, items } = block(from);
    const one = { kind, found, items: items ?? [{ first: from, last: from + found.length - 1, depth: 0, sure: true }] };
    all.push(...found);
    written.push(...one.items);
    // A list further in can be under the last item of the one above it.
    const deep = kind === "list" && /^ {2}/.test(found[0] ?? "");
    const begins = kind !== "list" || gap.length > 0 || interrupts(found[0]);
    const apart = open.every(
      (above) => begins && parted(above.kind, kind, !!gap.length) && !(deep && above.kind === "list"),
    );
    if (apart) open = [];
    open.push(one);
    if (!apart) for (const { items } of open) for (const item of items) item.sure = false;
    // Raw HTML takes in the first line of the code right below it, and not the last one.
    torn ||= !apart && open.some((above) => above.kind === "html");
    if (torn) for (const item of one.items) item.sure = false;
  }
  // The first line across and the next one may be read as front matter.
  if (all[0] === "---" && !all[1]?.startsWith("title")) for (const one of written) one.sure = false;
  return { note: all.join("\n") + pick(["", "\n"]), written };
}

/** Every block of a note once. */
export function blocks(state: EditorState): Unit[] {
  const found = new Map<string, Unit>();
  for (let number = 1; number <= state.doc.lines; number++) {
    const unit = unitAt(state, state.doc.line(number).from, 10_000);
    if (unit && unit !== "unread" && unit.node) found.set(`${unit.item} ${unit.from}`, unit);
  }
  return [...found.values()];
}
