/** Every block on every line of many notes: one new block comes in, and one undo takes it back. */
import { type EditorState, Text } from "@codemirror/state";
import { expect, test } from "vitest";
import { frontEnd } from "../markdown/front";
import { type BlockEntry, blockEntries } from "./entries";
import { place, type Spot } from "./insert";
import { joined, type Shape, shape } from "./shape";
import { after, awkward, inLine, lines, open } from "./test-notes";
import { blocks, dice, randomNote } from "./test-random";

/** `BLOCK_NOTES=600` for a longer run than each time, with every kind of block in every place. */
const NOTES = Number(process.env.BLOCK_NOTES ?? 40);
const EACH = process.env.BLOCK_NOTES ? undefined : 3;
/** One letter that no note has by itself. */
const WORD = "새";
/**
 * Behind tabs and blanks in turn the editor's grammar reads the next line by the length of the text above it. There a
 * note reads otherwise with one more letter, whatever is put in; any other note reads the same with all of these.
 */
const LONGER = ["새글", "새글자", "새글자가", "새글자가나", "새글자가나다라마"];
/** What can be one of them all can. */
const KINDS = blockEntries.filter(({ id }) => !/^(?:h[^2]|diagram)$/.test(id));

/** Each block by itself with the word typed into it. */
const NEW: Record<string, Shape[]> = {
  text: [["Paragraph", WORD]],
  h2: [["ATXHeading2", WORD]],
  bullet: [["ListItem", ["Paragraph", WORD]]],
  number: [["ListItem", ["Paragraph", WORD]]],
  task: [["ListItem", ["Task", `[ ] ${WORD}`]]],
  quote: [["Blockquote", ["Paragraph", WORD]]],
  callout: [["Blockquote", ["Paragraph", `[!NOTE]\n${WORD}`]]],
  fold: [["Blockquote", ["Paragraph", `[!NOTE]- ${WORD}`]]],
  table: [["Table", `| ${WORD} |  |\n|---|---|\n|  |  |`]],
  code: [["FencedCode", `\`\`\`\n${WORD}\n\`\`\``]],
  rule: [
    ["HorizontalRule", "---"],
    ["Paragraph", WORD],
  ],
};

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

/** The lines without the blanks around them and with the same number everywhere. */
const plain = (text: string) =>
  text
    .split("\n")
    .map((line) => line.trim().replace(/^((?:> ?)*)\d+(?=[.)])/, "$11"))
    .filter((line) => !/^>*$/.test(line));

let [offered, tried] = [0, 0];
/** `apart`: the note as it is to read then, with a text by itself instead of the block. */
function check(state: EditorState, spot: Spot, apart: string, note: string) {
  const front = frontEnd(state.doc);
  for (let left = EACH ?? KINDS.length; left; left--) {
    const entry = KINDS[tried++ % KINDS.length] as BlockEntry;
    const where = `${entry.id} on ${JSON.stringify(spot.at === "below" ? inLine(state.sliceDoc(spot.unit.from, spot.unit.to)) : spot.from)} in ${JSON.stringify(state.doc.toString())}`;
    const placed = place(state, spot, entry);
    if (!placed) continue;
    offered++;
    // Throws when one undo does not give back the note.
    const now = lines(after(state, { spec: { changes: placed.changes, selection: { anchor: placed.cursor } } }));
    const typed = now.replace("¦", WORD);
    expect(frontEnd(Text.of(typed.split("\n"))), where).toBe(front);
    const readsWith = (word: string) =>
      without(shape(apart.replace(WORD, word).slice(front)), [["Paragraph", word]] satisfies Shape[]);
    const [wanted, was] = readsWith(WORD);
    const [rest, count] = without(shape(typed.slice(front)), NEW[entry.id] as Shape[]);
    expect(was, where).toBe(1);
    expect(count, where).toBe(1);
    const byLength = rest !== wanted && LONGER.some((word) => rest === readsWith(word)[0]);
    if (!byLength) expect(rest, where).toBe(wanted);
    // Every line of the note is still there, in its order.
    const all = plain(typed);
    let at = 0;
    for (const line of plain(note)) {
      at = all.indexOf(line, at) + 1;
      expect(at, `${line} ${where}`).toBeGreaterThan(0);
    }
  }
}

function everywhere(note: string, { pick }: ReturnType<typeof dice>) {
  const state = open(note);
  const { doc } = state;
  for (const unit of blocks(state)) {
    const lead = unit.item ? (/^[ \t]*/.exec(doc.lineAt(unit.from).text)?.[0] ?? "") : "";
    const apart = `${note.slice(0, unit.to)}\n\n${lead}${WORD}\n${note.slice(unit.to)}`;
    check(state, { at: "below", unit }, apart, note);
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
    const slash = open(`${above.join("")}${before}/표${below}`);
    const from = start + before.length;
    const blank = before.replace(/[-1.]/g, " ").trimEnd();
    const gap = /[-1]/.test(before) ? "" : `${blank}\n`;
    const apart = `${above.join("")}${gap}${before}${WORD}\n${blank}${below}`;
    check(slash, { at: "slash", from, to: from + 2 }, apart, note);
  }
}

test.each(awkward)("%s", (_, note) => {
  everywhere(note, dice(3));
});

test.each(Array.from({ length: Math.ceil(NOTES / 10) }, (_, index) => index))("ten random notes: %i", (index) => {
  for (let seed = index * 10; seed < Math.min(NOTES, index * 10 + 10); seed++) {
    everywhere(randomNote(seed).note, dice(seed));
  }
});

test("most of what is tried can stand there", () => {
  expect(offered).toBeGreaterThan(0.5 * tried);
});
