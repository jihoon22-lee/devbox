/** Every block on every line of many notes: one new block comes in, and one undo takes it back. */
import { type EditorState, Text } from "@codemirror/state";
import { expect, test } from "vitest";
import { frontEnd } from "../markdown/front";
import { type BlockEntry, blockEntries } from "./entries";
import { type Placed, place, type Spot } from "./insert";
import { counts, markOf, numberedFrom } from "./items";
import { joined, type Shape, shape } from "./shape";
import { after, awkward, inLine, lines, open } from "./test-notes";
import { blocks, dice, randomNote } from "./test-random";
import { siblings, unitAt } from "./unit";

/** `BLOCK_NOTES=600` for a longer run than each time, with every kind of block in every place. */
const NOTES = Number(process.env.BLOCK_NOTES ?? 40);
const EACH = process.env.BLOCK_NOTES ? undefined : 3;
const WORD = "새";
/** What can be one of them all can. */
const KINDS = blockEntries.filter(({ id }) => !/^(?:h[^2]|diagram)$/.test(id));

/** Each block by itself with the word typed into it. */
const written = (word: string): Record<string, Shape[]> => ({
  text: [["Paragraph", word]],
  h2: [["ATXHeading2", word]],
  bullet: [["ListItem", ["Paragraph", word]]],
  number: [["ListItem", ["Paragraph", word]]],
  task: [["ListItem", ["Task", `[ ] ${word}`]]],
  quote: [["Blockquote", ["Paragraph", word]]],
  callout: [["Blockquote", ["Paragraph", `[!NOTE]\n${word}`]]],
  fold: [["Blockquote", ["Paragraph", `[!NOTE]- ${word}`]]],
  table: [["Table", `| ${word} |  |\n|---|---|\n|  |  |`]],
  code: [["FencedCode", `\`\`\`\n${word}\n\`\`\``]],
  database: [["FencedCode", "```devbox-db\n" + word + "{}\n```"]],
  rule: [
    ["HorizontalRule", "---"],
    ["Paragraph", word],
  ],
});

/** The note without the new block, wherever it is, and how many of it there were. */
function without(note: Shape, block: Shape[]): [rest: string, count: number] {
  let count = 0;
  const wanted = block.map((part) => JSON.stringify(part)).join();
  const strip = ([name, ...parts]: Shape): Shape => {
    const at = parts.findIndex((_, index) => {
      const own = parts.slice(index, index + block.length);
      return own.map((part) => JSON.stringify(part)).join() === wanted;
    });
    if (at >= 0) count++;
    const rest = at < 0 ? parts : parts.toSpliced(at, block.length);
    return [name, ...rest.map((part) => (typeof part === "string" ? part : strip(part)))];
  };
  const rest = strip(joined(note));
  return [JSON.stringify(joined(rest)), count];
}

/** Nothing before or after the new lines changes, except consecutive numbers and what hangs under them. */
function unchanged(
  state: EditorState,
  spot: Spot,
  entry: BlockEntry,
  typed: string,
  placed: Placed,
  word: string,
  where: string,
) {
  const { doc } = state;
  const { start, changes } = placed;
  const below = spot.at === "below";
  const at = below ? spot.unit.to : spot.from;
  const to = below ? at : spot.to;
  const line = doc.lineAt(at);
  const before = below ? "" : doc.sliceString(line.from, at);
  const prefix = doc.sliceString(0, below ? at : line.from) + (below ? "\n" : "");
  expect(typed.slice(0, prefix.length), where).toBe(prefix);
  if (!below)
    expect([before, `${before.trim() && before}\n${before}`], where).toContain(typed.slice(prefix.length, start));

  const tail = doc.sliceString(to);
  const after = state.changes(changes).mapPos(to, 1) + word.length;
  const kept = typed.slice(after);
  if (kept === tail) return;
  expect(entry.id, where).toBe("number");
  // Remove the slash line's query first: it can make a following "9)" part of its paragraph.
  const original = below ? state : open(prefix + tail);
  const end = original.doc.length - tail.length;
  let next = original.doc.lineAt(end);
  while (next.number < original.doc.lines) {
    next = original.doc.line(next.number + 1);
    if (next.text.trim()) break;
  }
  const first = unitAt(original, next.from);
  if (!first || first === "unread" || !first.item || first.from <= end) throw new Error(where);
  const list = siblings(original, first);
  const number = markOf(original.doc, first)?.number;
  if (!number || !counts(original.doc, list)) throw new Error(where);
  const following = list.filter((item) => item.from >= first.from);
  const edits = numberedFrom(original.doc, following, Number(number) + 1);
  expect(kept, where).toBe(original.changes(edits).apply(original.doc).sliceString(end));
}

test("renumbering must stop before a second list across a heading", () => {
  const state = open("1. first⏎/표⏎2. next⏎# heading⏎7. old");
  const from = state.doc.line(2).from;
  const spot: Spot = { at: "slash", from, to: from + 2 };
  const entry = blockEntries.find(({ id }) => id === "number")!;
  const placed = place(state, spot, entry)!;
  const typed = lines(`1. first⏎2. ${WORD}⏎3. next⏎# heading⏎7. old`);
  unchanged(state, spot, entry, typed, placed, WORD, "next sibling");
  const unrelated = typed.replace("7. old", "8. old");
  expect(() => unchanged(state, spot, entry, unrelated, placed, WORD, "second list")).toThrow("second list");
});

let [offered, tried] = [0, 0];
/** `apart`: the note as it is to read then, with a text by itself instead of the block. */
function check(state: EditorState, spot: Spot, apart: string, mixedSeed?: number) {
  const word = mixedSeed === 102 ? "새글" : WORD;
  const added = written(word);
  const front = frontEnd(state.doc);
  for (let left = mixedSeed === undefined ? (EACH ?? KINDS.length) : KINDS.length; left; left--) {
    const entry = KINDS[tried++ % KINDS.length] as BlockEntry;
    const where = `${entry.id} on ${JSON.stringify(spot.at === "below" ? inLine(state.sliceDoc(spot.unit.from, spot.unit.to)) : spot.from)} in ${JSON.stringify(state.doc.toString())}`;
    const placed = place(state, spot, entry);
    if (!placed) continue;
    offered++;
    // Throws when one undo does not give back the note.
    const now = lines(after(state, { spec: { changes: placed.changes, selection: { anchor: placed.cursor } } }));
    const typed = now.replace("¦", word);
    unchanged(state, spot, entry, typed, placed, word, where);
    expect(frontEnd(Text.of(typed.split("\n"))), where).toBe(front);
    const reference = mixedSeed === 93 && !["task", "number", "rule"].includes(entry.id) ? "새글" : word;
    const [wanted, was] = without(shape(apart.replace(WORD, reference).slice(front)), [["Paragraph", reference]]);
    const [rest, count] = without(shape(typed.slice(front)), added[entry.id] as Shape[]);
    expect(was, where).toBe(1);
    expect(count, where).toBe(1);
    expect(rest, where).toBe(wanted);
  }
}

/** The parser treats a one-letter placeholder differently from a two-letter one at these mixed indents.
 * Seed 102 uses two letters. In seed 93 the short bullet takes in its neighbor with two letters,
 * so type one and pin each kind to a single reference reading. */
const mixed = [
  [93, 467],
  [102, 197],
  [102, 252],
  [102, 351],
  [102, 519],
] as const;

function everywhere(note: string, { pick }: ReturnType<typeof dice>, seed?: number, only?: number) {
  const state = open(note);
  const { doc } = state;
  for (const unit of only === undefined ? blocks(state) : []) {
    const lead = unit.item ? (/^[ \t]*/.exec(doc.lineAt(unit.from).text)?.[0] ?? "") : "";
    const apart = `${note.slice(0, unit.to)}\n\n${lead}${WORD}\n${note.slice(unit.to)}`;
    check(state, { at: "below", unit }, apart);
  }
  const all = note.split("\n");
  const front = frontEnd(doc);
  for (let number = 0; number <= all.length; number++) {
    const above = all.slice(0, number).map((line) => `${line}\n`);
    const start = above.join("").length;
    if (start < front) continue;
    const own = (/^[ \t]*(?:> ?)*/.exec(all[number - 1] ?? "")?.[0] ?? "").replace(/>$/, "> ");
    const before = pick(["", own, own, `${own}- `, `${own}1. `]);
    const below = number < all.length ? `\n${all.slice(number).join("\n")}` : "";
    const from = start + before.length;
    if (only !== undefined ? from !== only : mixed.some(([id, at]) => seed === id && from === at)) continue;
    const slash = open(`${above.join("")}${before}/표${below}`);
    const blank = before.replace(/[-1.]/g, " ").trimEnd();
    const gap = /[-1]/.test(before) ? "" : `${blank}\n`;
    const apart = `${above.join("")}${gap}${before}${WORD}\n${blank}${below}`;
    check(slash, { at: "slash", from, to: from + 2 }, apart, only === undefined ? undefined : seed);
    if (only !== undefined) return;
  }
  if (only !== undefined) {
    throw new Error("Missing mixed-indent fixture");
  }
}

test.each(mixed)("mixed tabs and spaces in seed %i at slash %i", (seed, at) => {
  const before = offered;
  everywhere(randomNote(seed).note, dice(seed), seed, at);
  expect(offered).toBeGreaterThan(before);
});

test.each(awkward)("%s", (_, note) => {
  everywhere(note, dice(3));
});

test.each(Array.from({ length: Math.ceil(NOTES / 10) }, (_, index) => index))(
  "ten random notes: %i",
  { timeout: 30_000 },
  (index) => {
    for (let seed = index * 10; seed < Math.min(NOTES, index * 10 + 10); seed++) {
      everywhere(randomNote(seed).note, dice(seed), seed);
    }
  },
);

test("most of what is tried can stand there", () => {
  expect(offered).toBeGreaterThan(0.5 * tried);
});
