/** Every command on every block of many notes: what is done changes that block alone, and one undo takes it back. */
import { writeFileSync } from "node:fs";
import type { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { frontEnd } from "../markdown/front";
import { duplicate, move, moveTo, remove } from "./move";
import type { Planned } from "./plan";
import { entries } from "./shape";
import { after, awkward, open } from "./test-notes";
import { siblings, type Unit, unitAt } from "./unit";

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
  const list = (depth = 0, lead = ""): string[] => {
    const found: string[] = [];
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
      const left = [...lines];
      if (name === "delete") {
        expect(write(read).join("\n"), where).toBe(without(before, at, size));
        for (const line of own) left.splice(left.indexOf(line), 1);
      } else if (name === "copy") {
        expect(write(read), where).toEqual(write(before.toSpliced(at, 0, ...mine)));
        left.push(...own);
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
});
