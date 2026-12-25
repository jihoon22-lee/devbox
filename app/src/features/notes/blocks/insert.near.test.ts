/** Only what is near is read, and the answer is the same as from the whole note. */
import { type EditorState, StateEffect, Text } from "@codemirror/state";
import { afterEach, expect, test, vi } from "vitest";
import { missing } from "../editor/apart";
import { front } from "../editor/front";
import { slash } from "../editor/slash";
import { frontEnd } from "../markdown/front";
import { noteParser } from "../markdown/language";
import { blockEntries } from "./entries";
import { fitting, groundOf, insertable, place, type Spot } from "./insert";
import { open } from "./test-notes";
import { dice, randomNote } from "./test-random";

afterEach(() => vi.restoreAllMocks());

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
  const body = note.slice(front);
  const exists = noteParser
    .parse(body)
    .topNode.getChildren("FencedCode")
    .some((node) => {
      const info = node.getChild("CodeInfo");
      return info && /^devbox-db(?:\s|$)/.test(body.slice(info.from, info.to));
    });
  return blockEntries.flatMap((entry) => {
    if (entry.id === "database" && exists) return [];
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

/** Count document reads as well as the parser's input, including iteration on trial documents. */
function reads(doc: Text) {
  let count = 0;
  const slice = vi.spyOn(doc, "sliceString");
  const line = vi.spyOn(doc, "line");
  const at = vi.spyOn(doc, "lineAt");
  const iterate = Text.prototype.iterLines;
  vi.spyOn(Text.prototype, "iterLines").mockImplementation(function (this: Text, from, to) {
    const cursor = iterate.call(this, from, to);
    const next = cursor.next.bind(cursor);
    cursor.next = () => {
      const line = next();
      if (!line.done) count += line.value.length + 1;
      return line;
    };
    return cursor;
  });
  return () =>
    count +
    [...slice.mock.results, ...line.mock.results, ...at.mock.results].reduce((n, result) => n + result.value.length, 0);
}

const editing = (note: string) => open(note).update({ effects: StateEffect.appendConfig.of([front, slash]) }).state;

test("a typed slash updates only nearby summary markers and does not scan for a closing delimiter", () => {
  const state = editing(`---\n${"가\n\n".repeat(8000)}¦`);
  const read = reads(state.doc);
  const next = state.update(state.replaceSelection("/"), { userEvent: "input.type" }).state;
  expect(next.field(front)).toBe(0);
  expect(read()).toBeLessThan(20 * 1024);
});

test("an open front delimiter does not make each new line scan the note", () => {
  const state = editing(`---\n${"글\n\n".repeat(8000)}- 가\n글`);
  const read = reads(state.doc);
  expect(missing(state, state.doc.length)?.above).toBe(state.doc.length - 2);
  expect(read()).toBeLessThan(20 * 1024);
});

test.each(["가", "---", "<!-- devbox:summary:pc -->\n- 일\n<!-- /devbox:summary -->"])(
  "under a log of 285 KiB little is read after %s",
  (start) => {
    const log = many(4300, (i) => `2026-12-24 14:03:11 서버가 요청 ${i} 하나를 처리했습니다 200 OK`).join("\n");
    expect(new TextEncoder().encode(log).length).toBeGreaterThan(285 * 1024);
    const note = `${start}\n\n\`\`\`text\n${log}\n\`\`\`\n\n/`;
    const state = editing(note);
    const documentRead = reads(state.doc);
    const parse = vi.spyOn(noteParser, "parse");
    const can = insertable(state, { at: "slash", from: note.length - 1, to: note.length });
    expect(can.size).toBe(blockEntries.length - Number(start === "---"));
    expect(documentRead()).toBeLessThan(20 * 1024);
    const read = parse.mock.calls.reduce((sum, [text]) => sum + (text as string).length, 0);
    expect(parse).toHaveBeenCalled();
    expect(read).toBeLessThan(20 * 1024);
  },
);

test("the protected part follows edits to its markers and the surrounding lines", () => {
  const start = "<!-- devbox:summary:pc -->";
  const end = "<!-- /devbox:summary -->";
  let state = editing(`${start}\n\n/\n\n${end}\n`);
  const allowed = () => {
    const from = state.doc.toString().indexOf("/\n");
    return insertable(state, { at: "slash", from, to: from + 1 }).has("h1");
  };
  expect(allowed()).toBe(false);
  state = state.update({
    changes: [
      { from: 0, insert: "위\n" },
      { from: state.doc.length, insert: "아래" },
    ],
  }).state;
  expect(allowed()).toBe(false);
  const at = state.doc.toString().indexOf(end);
  state = state.update({ changes: { from: at, insert: " " } }).state;
  expect(allowed()).toBe(true);
  state = state.update({ changes: { from: at, to: at + 1 } }).state;
  expect(allowed()).toBe(false);
  state = state.update({ changes: { from: at, insert: `${start}\n` } }).state;
  expect(allowed()).toBe(true);
});
