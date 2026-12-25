/** Every command on every block of many notes: what is done changes that block alone, and one undo takes it back. */
import { writeFileSync } from "node:fs";
import type { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { frontEnd } from "../markdown/front";
import { type BlockKind, convert, kindsFor } from "./convert";
import { level } from "./level";
import { duplicate, move, moveTo, remove } from "./move";
import type { Planned } from "./plan";
import { entries } from "./shape";
import { after, awkward, open } from "./test-notes";
import { siblings, span, type Unit, unitAt } from "./unit";

/** `BLOCK_NOTES=600` for a longer run than each time; the counts go to the file `BLOCK_COUNTS`. */
const NOTES = Number(process.env.BLOCK_NOTES ?? 60);

/** Always the same numbers for a seed (mulberry32). */
function dice(seed: number) {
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
interface Written {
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
function randomNote(seed: number): { note: string; written: Written[] } {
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
function blocks(state: EditorState): Unit[] {
  const found = new Map<string, Unit>();
  for (let number = 1; number <= state.doc.lines; number++) {
    const unit = unitAt(state, state.doc.line(number).from, 10_000);
    if (unit && unit !== "unread" && unit.node) found.set(`${unit.item} ${unit.from}`, unit);
  }
  return [...found.values()];
}

const unlisted = (line: string) => line.replace(/^[ \t]*(?:(?:[-*+]|\d+[.)])(?=[ \t]|$))?[ \t]*/, "");

/** The lines in order of the alphabet: as they are, and those of lists without what a list needs in front. */
function linesOf(text: string, units: readonly Unit[]): string[] {
  let from = 0;
  const found: string[] = [];
  for (const line of text.split("\n")) {
    const listed = units.some((unit) => unit.item && unit.from <= from && from <= unit.to);
    if (line.trim()) found.push(listed ? unlisted(line) : line);
    from += line.length + 1;
  }
  return found.sort();
}

type Entry = ReturnType<typeof entries>[number];
const write = (all: readonly Entry[]) => all.map((entry) => JSON.stringify(entry));
const without = (all: readonly Entry[], from: number, count: number) => write(all.toSpliced(from, count)).join("\n");

/** What is left when the entries of the block are taken out, wherever they stand. */
function rests(all: readonly Entry[], mine: readonly Entry[]): string[] {
  return all.flatMap((_, start) => {
    const same = mine.every(([, list, text], index) => {
      const entry = all[start + index];
      return entry?.[1] === list && entry[2] === text;
    });
    return same ? [without(all, start, mine.length)] : [];
  });
}

/** Lines without what a command that changes the kind puts in or takes out. */
const bare = (all: readonly string[]) =>
  all
    .map((line) => line.replace(/^[ \t]*(?:(?:[-*+]|\d+[.)]|#+|>|\[[ xX]\]|\[!NOTE\])(?=[ \t]|$)[ \t]*)*/, ""))
    .filter((line) => line && !/^`+$/.test(line))
    .sort();

/** The numbers of the list that an item is in. */
const numbers = (state: EditorState, item: Unit) =>
  siblings(state, item).map(({ node }) => {
    const mark = node?.getChild("ListMark");
    return Number.parseInt(mark ? state.sliceDoc(mark.from, mark.to) : "", 10);
  });

/** What the numbers of the list are to be that a command takes an item out of or puts one into, by its first line. */
function numbering(name: string, state: EditorState, unit: Unit): { from: number; want: number[] } | null {
  const outer = unit.node?.parent?.parent;
  const item = name === "back" && outer ? span(state.doc, outer, true) : unit;
  if (name.startsWith("to ") || !item.item || item.node?.parent?.name !== "OrderedList") return null;
  const all = siblings(state, item);
  const from = all[0]?.from ?? 0;
  const first = unitAt(state, from, 10_000);
  // On the line of another item it cannot be found again.
  if (!first || first === "unread" || first.node?.from !== all[0]?.node?.from) return null;
  const at = all.findIndex((one) => one.from === item.from);
  const was = numbers(state, item);
  const start = was[0] ?? 0;
  const more = { copy: 1, back: 1, delete: -1, deeper: -1 }[name] ?? 0;
  if (was.every((number, index) => number === start + index))
    return { from, want: Array.from({ length: was.length + more }, (_, index) => start + index) };
  if (!more) return { from, want: was };
  return { from, want: more > 0 ? was.toSpliced(at, 0, was[at] ?? 0) : was.toSpliced(at, 1) };
}

const tally: Record<string, number> = {};
const count = (name: string) => {
  tally[name] = (tally[name] ?? 0) + 1;
};

/** On each line of what was written the block that is found has the same lines and is as deep. */
function found(state: EditorState, note: string, written: readonly Written[]) {
  const { doc } = state;
  const owners = new Map<number, Written>();
  // What is in an item comes behind it.
  for (const one of written) for (let line = one.first; line <= one.last; line++) owners.set(line, one);
  for (const [number, { first, last, depth, sure }] of owners) {
    if (!sure) continue;
    const line = doc.line(number);
    const unit = unitAt(state, line.from, 10_000);
    const where = `line ${number} of ${JSON.stringify(note)}`;
    if (!line.text.trim()) expect(unit, where).toBeNull();
    else if (!unit || unit === "unread") throw new Error(`No block on ${where}`);
    else {
      let deep = 0;
      for (let node = unit.item ? unit.node : null; node; node = node.parent) if (node.name === "ListItem") deep++;
      const is = { first: doc.lineAt(unit.from).number, last: doc.lineAt(unit.to).number, depth: deep };
      expect(is, where).toEqual({ first, last, depth });
    }
  }
}

/** The lines in their order, without what stands in front of an item. */
const texts = (lines: readonly string[]) => lines.filter((line) => line.trim()).map(unlisted);

/** A command has touched the lines that were written for the block, and no others. */
function touched(name: string, note: string, now: string, { first, last }: Written, where: string) {
  const all = note.split("\n");
  const [above, own] = [texts(all.slice(0, first - 1)), texts(all.slice(first - 1, last))];
  const [below, is] = [texts(all.slice(last)), texts(now.split("\n"))];
  const rest = [...above, ...below];
  if (name === "delete") expect(is, where).toEqual(rest);
  else if (name === "copy") expect(is, where).toEqual([...above, ...own, ...own, ...below]);
  else if (name === "deeper" || name === "back") expect(is, where).toEqual([...above, ...own, ...below]);
  else if (name.startsWith("to ")) {
    expect(is.slice(0, above.length), where).toEqual(above);
    expect(is.slice(is.length - below.length), where).toEqual(below);
  } else {
    const places = Array.from({ length: rest.length + 1 }, (_, at) => rest.toSpliced(at, 0, ...own).join("\n"));
    expect(places, where).toContain(is.join("\n"));
  }
}

/** What a command has done to a note is what it should have, or nothing at all. */
function check(note: string, picked: (count: number) => number, written: readonly Written[] = []) {
  const state = open(note);
  const body = frontEnd(state.doc);
  const units = blocks(state);
  const before = entries(note.slice(body));
  const lines = linesOf(note, units);
  for (const unit of units) {
    const beside = [...siblings(state, unit), null];
    const commands: [string, Planned][] = [
      ["up", move(state, unit, -1)],
      ["down", move(state, unit, 1)],
      ["far", moveTo(state, unit, beside[picked(beside.length)] ?? null)],
      ["copy", duplicate(state, unit)],
      ["delete", remove(state, unit)],
      ["deeper", level(state, unit, 1)],
      ["back", level(state, unit, -1)],
      // What one heading can be all of them can.
      ...kindsFor(state, unit)
        .filter((kind) => !/^h[^2]$/.test(kind))
        .map((kind): [string, Planned] => [`to ${kind}`, convert(state, unit, kind)]),
    ];
    const { number } = state.doc.lineAt(unit.from);
    const wrote = written.find(({ first, depth, sure }) => sure && first === number && !!depth === unit.item);
    const [from, to] = wrote ? [state.doc.line(wrote.first).from, state.doc.line(wrote.last).to] : [unit.from, unit.to];
    // What is read up to the block and to its end tells which entries are its own.
    const at = entries(note.slice(body, from)).length;
    const size = entries(note.slice(body, to)).length - at;
    const mine = before.slice(at, at + size);
    const own = linesOf(note.slice(from, to), [{ ...unit, from: 0, to: to - from }]);
    for (const [name, planned] of commands) {
      if ("refused" in planned) {
        count(`${name}: ${planned.refused}`);
        continue;
      }
      count(`${name}: done`);
      const where = `${name} ${JSON.stringify(state.sliceDoc(unit.from, unit.to))} in ${JSON.stringify(note)}`;
      // Throws when one undo does not give back the note.
      after(state, planned);
      const next = open(state.update(planned.spec).newDoc.toString());
      const now = next.doc.toString();
      if (wrote) touched(name, note, now, wrote, where);
      const read = entries(now.slice(body));
      const list = numbering(name, state, unit);
      const top = list?.want.length ? unitAt(next, list.from, 10_000) : null;
      // Another list may have come behind it.
      if (list && top && top !== "unread")
        expect(numbers(next, top).slice(0, list.want.length), where).toEqual(list.want);
      const left = [...lines];
      if (name === "delete") {
        expect(write(read).join("\n"), where).toBe(without(before, at, size));
        for (const line of own) left.splice(left.indexOf(line), 1);
      } else if (name === "copy") {
        expect(write(read), where).toEqual(write(before.toSpliced(at, 0, ...mine)));
        left.push(...own);
      } else if (name === "deeper" || name === "back") {
        const by = name === "deeper" ? 1 : -1;
        const list = read[at]?.[1] ?? "";
        const moved = mine.map(([depth, was, text], index): Entry => [depth + by, index ? was : list, text]);
        expect(write(read), where).toEqual(write(before.toSpliced(at, size, ...moved)));
      } else if (name.startsWith("to ")) {
        const under = unit.item ? size - 1 : 0;
        expect(without(read, at, 1), where).toBe(without(before, at, size - under));
        const kind = name.slice(3) as BlockKind;
        const listed = { bullet: "-", task: "-", number: "1" }[kind as string] ?? "";
        expect(read[at]?.slice(0, 2), where).toEqual([before[at]?.[0], listed]);
        expect(read[at]?.[2].startsWith('[["Task"'), where).toBe(kind === "task");
        const rest = linesOf(now, blocks(next));
        for (const line of own) left.splice(left.indexOf(line), 1);
        for (const line of left) expect(rest.splice(rest.indexOf(line), 1), where).toEqual([line]);
        expect(bare(rest), where).toEqual(bare(own));
        continue;
      } else {
        // Two equal blocks can change places.
        if (now !== note) expect(write(read), where).not.toEqual(write(before));
        expect(rests(read, mine), where).toContain(without(before, at, size));
      }
      expect(linesOf(now, blocks(next)), where).toEqual(left.sort());
    }
  }
}

test("the blocks that are found are those that were written", () => {
  let [all, sure] = [0, 0];
  // Many more notes than the commands are tried on: two kinds of blocks seldom stand right below each other.
  for (let seed = 0; seed < Math.max(NOTES, 600); seed++) {
    const { note, written } = randomNote(seed);
    found(open(note), note, written);
    all += written.length;
    sure += written.filter((one) => one.sure).length;
  }
  tally.written = all;
  tally.compared = sure;
  expect(sure).toBeGreaterThan(0.4 * all);
});

test.each(awkward)("%s", (_, note) => {
  check(note, dice(1).below);
});

test.each(Array.from({ length: Math.ceil(NOTES / 10) }, (_, index) => index))("ten random notes: %i", (index) => {
  for (let seed = index * 10; seed < Math.min(NOTES, index * 10 + 10); seed++) {
    const { note, written } = randomNote(seed);
    check(note, dice(seed).below, written);
  }
});

test("most of what is tried is done", () => {
  if (process.env.BLOCK_COUNTS) writeFileSync(process.env.BLOCK_COUNTS, JSON.stringify(tally, null, 1));
  const all = (end: string) =>
    Object.entries(tally).reduce((sum, [name, times]) => (name.endsWith(end) ? sum + times : sum), 0);
  expect(all("done")).toBeGreaterThan(10 * all("differs"));
  // What the menu offers can be done.
  expect(Object.keys(tally).filter((name) => name.startsWith("to "))).toEqual(
    expect.arrayContaining(
      ["text", "h2", "bullet", "number", "task", "quote", "callout", "code"].map((kind) => `to ${kind}: done`),
    ),
  );
  expect(Object.keys(tally).filter((name) => /^to (?!.*: done$)/.test(name))).toEqual([]);
});
