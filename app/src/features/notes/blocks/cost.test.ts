import type { EditorState } from "@codemirror/state";
import { afterEach, expect, test, vi } from "vitest";
import { noteParser } from "../markdown/language";
import { convert } from "./convert";
import { level } from "./level";
import { duplicate, move, moveTo, remove } from "./move";
import { blockIn, open } from "./test-notes";
import type { Unit } from "./unit";

const line = "2026-12-25T09:00:00Z INFO 데몬이 시작했습니다 id=0123456789\n";
const log = `\`\`\`log\n${line.repeat(Math.ceil((285 * 1024) / Buffer.byteLength(line)))}\`\`\``;
const above = "# 제목\n\n앞\n\n둘째\n\n- 가\n- 나\n\n| a |\n|---|\n# 표 아래\n글\n\n셋째\n\n넷째\n\n다섯째";
const below = "여섯째\n\n일곱째\n\n여덟째\n\n아홉째\n\n열째\n";
const note = `${above}\n\n${log}\n\n${below}`;

afterEach(() => {
  vi.restoreAllMocks();
});

/** The text from one word of the note to another. */
const part = ([first, last]: [string, string]) => note.slice(note.indexOf(first), note.indexOf(last) + last.length);

/** Which parts of the note a command has to read, and how many ways it has to try. */
test.each<[string, string, (state: EditorState, unit: Unit) => ReturnType<typeof move>, [string, string][], number]>([
  ["moving", "둘째", (state, unit) => move(state, unit, 1), [["# 제목", "# 표 아래"]], 1],
  ["moving an item", "나", (state, unit) => move(state, unit, -1), [["앞", "# 표 아래"]], 1],
  ["moving with blank lines", "| a |", (state, unit) => move(state, unit, 1), [["둘째", "셋째"]], 3],
  [
    "moving past the log",
    "앞",
    (state, unit) => moveTo(state, unit, blockIn(state, "아홉째")),
    [
      ["# 제목", "|---|"],
      ["여섯째", "열째"],
      ["앞", "앞"],
    ],
    1,
  ],
  ["copying", "둘째", duplicate, [["# 제목", "|---|"]], 1],
  ["deleting", "아홉째", remove, [["일곱째", "열째"]], 1],
  ["indenting", "나", (state, unit) => level(state, unit, 1), [["앞", "# 표 아래"]], 1],
  ["changing the kind", "둘째", (state, unit) => convert(state, unit, "h1"), [["# 제목", "|---|"]], 1],
])("%s reads no more than the blocks around it", (_, block, command, parts, tries) => {
  const state = open(note);
  const unit = blockIn(state, block);
  const parse = vi.spyOn(noteParser, "parse");
  expect(command(state, unit)).toHaveProperty("spec");
  const read = parse.mock.calls.reduce((sum, [text]) => sum + text.length, 0);
  const around = parts.reduce((sum, ends) => sum + part(ends).length, 0);
  expect(read).toBeGreaterThan(0);
  expect(read).toBeLessThanOrEqual(around * 2 * (1 + tries));
});
