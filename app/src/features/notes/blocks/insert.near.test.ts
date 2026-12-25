/** Only what is near is read, and the answer is the same as from the whole note. */
import { type EditorState, Text } from "@codemirror/state";
import { expect, test, vi } from "vitest";
import { frontEnd } from "../markdown/front";
import { noteParser } from "../markdown/language";
import { blockEntries } from "./entries";
import { fitting, groundOf, insertable, place, type Spot } from "./insert";
import { open } from "./test-notes";
import { dice, randomNote } from "./test-random";

const many = (count: number, line: (index: number) => string) => Array.from({ length: count }, (_, i) => line(i));
/** Blocks of more than 4 KiB. */
const LONG: string[][] = [
  ["```text", ...many(120, (i) => (i % 7 ? `2026-12-24 14:03:${i} 요청 하나를 처리했습니다 200` : "# 아님")), "```"],
  ["~~~", "```", ...many(120, (i) => `- 아님 ${i} ${"글".repeat(40)}`), "```", "~~~"],
  ["<div>", ...many(120, (i) => `<p>${i} ${"글".repeat(40)}</p>`), "</div>"],
  ["<!--", ...many(120, (i) => (i % 5 ? `${i} ${"글".repeat(40)}` : "")), "-->"],
  many(120, (i) => `긴 문단 ${i} ${"글".repeat(40)}`),
  [...many(120, (i) => `긴 제목 ${i} ${"글".repeat(40)}`), "==="],
  ["| a | b |", "|---|---|", ...many(120, (i) => `| ${i} | ${"글".repeat(40)} |`)],
  many(120, (i) => `    코드 ${i} ${"글".repeat(40)}`),
  many(120, (i) => `[${i}]: https://e.com/${"a".repeat(40)}`),
];

/** What the whole note says: where the block would begin for each that can stand there. */
function whole(state: EditorState, from: number, to: number): [string, number][] {
  const note = state.doc.toString();
  const line = state.doc.lineAt(from).from;
  const front = frontEnd(state.doc);
  const ground = groundOf(note.slice(0, line), note.slice(line, from), note.slice(to));
  if (!ground) return [];
  const tries = [false, true].flatMap((below) => [false, true].map((above) => [above, below] as const));
  return blockEntries.flatMap((entry) => {
    const made = fitting(ground, entry, tries, ({ text }) => frontEnd(Text.of(text.split("\n"))) === front);
    return made ? [[entry.id, made.start] as [string, number]] : [];
  });
}

test.each(Array.from({ length: 30 }, (_, seed) => seed))(
  "beside long blocks the answer is that of the whole note: %i",
  (seed) => {
    const { below, pick } = dice(seed);
    const parts = [randomNote(seed).note, ...many(3, () => pick(LONG).join("\n")), "가", "- 나\n  - 다"];
    const front = frontEnd(Text.of((parts[0] as string).split("\n")));
    const gap = () => pick(["\n\n", "\n\n", "\n"]);
    const all = parts.reduce((note, part) => (below(3) ? note + gap() + part : `${note}\n\n${part}`)).split("\n");
    const starts = all.flatMap((line, at) => (at && (!line || !all[at - 1]) ? [at] : []));
    for (let left = 3; left; left--) {
      const at = pick(starts);
      const before = pick(["", "", "", "- ", "  ", "> "]);
      const note = all.toSpliced(at, 0, `${before}/표`).join("\n");
      const from = all.slice(0, at).reduce((sum, { length }) => sum + length + 1, 0) + before.length;
      if (from < front) continue;
      const state = open(note);
      const spot: Spot = { at: "slash", from, to: from + 2 };
      const wanted = whole(state, from, from + 2);
      const where = `${before}/ on line ${at} of ${JSON.stringify(note)}`;
      expect([...insertable(state, spot)], where).toEqual(wanted.map(([id]) => id));
      const begins = blockEntries.flatMap((entry) => {
        const placed = place(state, spot, entry);
        return placed ? [[entry.id, placed.start]] : [];
      });
      expect(begins, where).toEqual(wanted);
    }
  },
);

test("under a log of 285 KiB little is read", () => {
  const log = many(4300, (i) => `2026-12-24 14:03:11 서버가 요청 ${i} 하나를 처리했습니다 200 OK`).join("\n");
  expect(new TextEncoder().encode(log).length).toBeGreaterThan(285 * 1024);
  const note = `가\n\n\`\`\`text\n${log}\n\`\`\`\n\n/`;
  const state = open(note);
  const parse = vi.spyOn(noteParser, "parse");
  const can = insertable(state, { at: "slash", from: note.length - 1, to: note.length });
  expect(can.size).toBe(blockEntries.length);
  const read = parse.mock.calls.reduce((sum, [text]) => sum + (text as string).length, 0);
  expect(parse).toHaveBeenCalled();
  expect(read).toBeLessThan(20 * 1024);
});
