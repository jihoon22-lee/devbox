import { expect, test } from "vitest";
import { bigNote, typingPlace } from "../e2e/big-note";
import { hangulSteps } from "../e2e/hangul";

/** What the steps leave on the screen: everything committed or typed plainly, then the last preview. */
const rejoin = (text: string) => {
  const steps = hangulSteps(text);
  return steps.map((step) => step.commit + step.plain).join("") + (steps.at(-1)?.preview ?? "");
};
const shown = (text: string) => hangulSteps(text).map((step) => [step.commit, step.preview]);

test("a syllable grows one jamo at a time on the two-set keys", () => {
  expect(hangulSteps("한").map((step) => [step.code, step.preview])).toEqual([
    ["KeyG", "ㅎ"],
    ["KeyK", "하"],
    ["KeyS", "한"],
  ]);
  expect(hangulSteps("꼐")[0]).toMatchObject({ code: "KeyR", shift: true, preview: "ㄲ" });
  expect(hangulSteps("꼐")[1]).toMatchObject({ code: "KeyP", shift: true, preview: "꼐" });
});

test("a final consonant moves on to the next syllable", () => {
  expect(shown("가가")).toEqual([
    ["", "ㄱ"],
    ["", "가"],
    ["", "각"],
    ["가", "가"],
  ]);
  // Only the second consonant of a double final moves.
  expect(shown("갑시").slice(-3)).toEqual([
    ["", "갑"],
    ["", "값"],
    ["갑", "시"],
  ]);
});

test("double finals and double vowels take two keys", () => {
  expect(shown("닭").map(([, preview]) => preview)).toEqual(["ㄷ", "다", "달", "닭"]);
  expect(shown("원").map(([, preview]) => preview)).toEqual(["ㅇ", "우", "워", "원"]);
});

test.each([
  "각아 각가",
  "읽고 앉아 없어 밟히다 괜찮아",
  "의외로 웬만한 뭐 봐요",
  "ㅋㅋ ㅠ",
  "Devbox에 memo 3개를 적었다. 끝",
])("the steps of %s add up to it", (text) => {
  expect(rejoin(text)).toBe(text);
});

test("a key that is not Hangul commits the syllable before it", () => {
  expect(hangulSteps("가 a").slice(2)).toEqual([
    { code: "", shift: false, commit: "가", preview: "", plain: " " },
    { code: "", shift: false, commit: "", preview: "", plain: "a" },
  ]);
});

test("a text the two-set keys would join differently is refused", () => {
  expect(() => hangulSteps("가ㄴ")).toThrow();
});

const bytesOf = (text: string) => new TextEncoder().encode(text).length;

test.each([32 * 1024, 256 * 1024, 2 * 1024 * 1024 - 1024])("a big note of %i bytes", (bytes) => {
  const note = bigNote(bytes);
  // Not one byte more: the largest one has to stay under what the app opens for editing.
  expect(bytesOf(note)).toBe(bytes);
  expect(note.startsWith("---\n")).toBe(true);
  expect(note.match(/^# .*$/m)?.[0]).toBe("# 큰 노트");
  expect(note.split("큰 노트")).toHaveLength(2);
  const sections = note.match(/^## /gm)?.length ?? 0;
  expect(note.match(/^```mermaid$/gm)?.length).toBe(Math.floor(sections / 8));
  for (const part of [/^ {4}- /m, /^- \[ \] /m, /^\| --- /m, /^> \[!note\]- /m, /^!\[그림\]\(/m, /^```rust$/m])
    expect(note).toMatch(part);
});

test("the typing place is inside a paragraph of the middle section", () => {
  const note = bigNote(32 * 1024);
  const at = typingPlace(note);
  const line = note.slice(note.lastIndexOf("\n", at - 1) + 1, note.indexOf("\n", at));
  expect(line).toMatch(/^[가-힣]/);
  expect(note.slice(0, at).endsWith(line)).toBe(true);
  // A blank line on both sides: not a list item, a table row or a callout's text.
  expect(note).toContain(`\n\n${line}\n\n`);
  expect(at).toBeGreaterThan(note.length * 0.4);
  expect(at).toBeLessThan(note.length * 0.6);
});
