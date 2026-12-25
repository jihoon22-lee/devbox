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

function randomNote(seed: number): string {
  const { below, pick } = dice(seed);
  const word = () =>
    pick(["가나", "문단 글", "**굵은** 글", "끝 `코드`", "[링크](https://e.com)", "😀 이모지"]) + below(100_000);
  const list = (depth = 0, under = ""): string[] => {
    const found: string[] = [];
    // A list may stand up to two blanks further in than it has to.
    const lead = under + pick(["", "", "", " ", "  "]);
    let kind = pick(["-", "-", "*", "1.", "1.", "1)", "0.", "- [ ]"]);
    const start = pick([1, 1, 1, 2, 8, 9, 98]);
    const [tab, mixed] = [below(5) === 0, below(5) === 0];
    for (let i = 0, count = 1 + below(4); i < count; i++) {
      if (mixed && i) kind = pick(["-", "1.", "- [x]"]);
      const mark = kind.replace("1", String(start + i));
      const inner = lead + (tab ? "\t" : " ".repeat(kind.startsWith("-") ? 2 : mark.length + 1));
      found.push(`${lead}${mark} ${below(12) ? word() : ""}`);
      if (below(7) === 0) found.push(`${pick([inner, ""])}${word()}`);
      if (below(9) === 0) found.push(`${inner}${word()}  `, `${inner}${word()}`);
      if (below(9) === 0) found.push("", `${inner}${word()}`);
      if (below(12) === 0)
        found.push(`${inner}\`\`\``, `${inner}${word()}`, "", `${inner}  ${word()}`, `${inner}\`\`\``);
      if (below(14) === 0) found.push(`${inner}> ${word()}`, `${inner}> - ${word()}`);
      if (below(16) === 0) found.push(`${inner}| a | b |`, `${inner}|---|---|`, `${inner}| 1 | ${word()} |`);
      if (depth < 3 && below(3) === 0) found.push(...list(depth + 1, inner));
      if (below(9) === 0 && i < count - 1) found.push("");
    }
    return found;
  };
  const block = () =>
    pick([
      () => word(),
      () => `${word()}  \n${word()}`,
      () => `${"#".repeat(1 + below(3))} ${word()}`,
      () => list().join("\n"),
      () => list().join("\n"),
      () => list().join("\n"),
      () => `> ${word()}\n> ${word()}`,
      () => `> [!NOTE] ${word()}\n> - ${word()}`,
      () => `| a | b |\n|---|:-:|\n| 1 | ${word()} |`,
      () => `\`\`\`js\n${word()}\n\n# 아님\n\`\`\``,
      () => `    ${word()}\n\n      ${word()}`,
      () => "```devbox-db\nid: a\n```",
      () => "---",
      () => `${word()}\n===`,
      () => `<div>\n${word()}\n</div>`,
      () => `<details>\n\n${word()}\n\n</details>`,
      () => `[^${below(9)}]: ${word()}${pick(["", `\n\n    ${word()}`])}`,
      () => `[${word()}]: https://e.com`,
    ])();
  let note = below(4) ? "" : `---\ntitle: ${word()}\ntags:\n  - a\n---\n${pick(["", "\n"])}`;
  for (let i = 0, count = 2 + below(6); i < count; i++)
    note += (i ? pick(["\n\n", "\n\n", "\n\n", "\n", "\n\n\n", "\n  \n"]) : "") + block();
  return note + pick(["", "\n"]);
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

/** The lines in order of the alphabet: as they are, and those of lists without what a list needs in front. */
function linesOf(text: string, units: readonly Unit[]): string[] {
  let from = 0;
  const found: string[] = [];
  for (const line of text.split("\n")) {
    const listed = units.some((unit) => unit.item && unit.from <= from && from <= unit.to);
    if (line.trim()) found.push(listed ? line.replace(/^[ \t]*(?:(?:[-*+]|\d+[.)])(?=[ \t]|$))?[ \t]*/, "") : line);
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

/** What a command has done to a note is what it should have, or nothing at all. */
function check(note: string, picked: (count: number) => number) {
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
    // What is read up to the block and to its end tells which entries are its own.
    const at = entries(note.slice(body, unit.from)).length;
    const size = entries(note.slice(body, unit.to)).length - at;
    const mine = before.slice(at, at + size);
    const own = linesOf(state.sliceDoc(unit.from, unit.to), [{ ...unit, from: 0, to: unit.to - unit.from }]);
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

test.each(awkward)("%s", (_, note) => {
  check(note, dice(1).below);
});

test.each(Array.from({ length: Math.ceil(NOTES / 10) }, (_, index) => index))("ten random notes: %i", (index) => {
  for (let seed = index * 10; seed < Math.min(NOTES, index * 10 + 10); seed++)
    check(randomNote(seed), dice(seed).below);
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
