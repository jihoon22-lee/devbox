import { closedText, dayStart, howText, inOneLine, pieces, questionText } from "./historyText";

afterEach(() => vi.unstubAllEnvs());

test("every way of closing has its words, also one this version does not know", () => {
  expect(["merged", "pullRequest", "discarded", "ended", "archived", "imported", null, "later"].map(howText)).toEqual([
    "병합함",
    "PR로 끝냄",
    "버림",
    "끝냄",
    "목록에서 정리",
    "가져옴",
    "닫힘",
    "닫힘",
  ]);
});

test("a time is one of this computer, and names its year only when that is another one", () => {
  vi.stubEnv("TZ", "Asia/Seoul");
  const now = Date.UTC(2026, 11, 25);
  expect(closedText(Date.UTC(2026, 11, 23, 5, 20), now)).toBe("12월 23일 14:20");
  // Already the next day here.
  expect(closedText(Date.UTC(2026, 11, 23, 15, 5), now)).toBe("12월 24일 00:05");
  expect(closedText(Date.UTC(2025, 11, 23, 5, 20), now)).toBe("2025년 12월 23일 14:20");
});

test("a day begins at midnight of this computer, and only a whole date is one", () => {
  vi.stubEnv("TZ", "Asia/Seoul");
  expect(dayStart("2026-12-23")).toBe(Date.UTC(2026, 11, 22, 15));
  expect(dayStart("2026-12-31", 1)).toBe(Date.UTC(2026, 11, 31, 15));
  // Being typed: the year 2 is not the year 1902.
  expect(new Date(dayStart("0002-12-23")!).getFullYear()).toBe(2);
  for (const no of [undefined, "", "2026-12", "2026-12-23T00:00", "x"]) expect(dayStart(no)).toBeUndefined();
});

test("words are asked for without the blanks around them, 200 characters at most", () => {
  expect(questionText("  병합 충돌 ")).toBe("병합 충돌");
  expect([...questionText("😀".repeat(201))]).toHaveLength(200);
});

test("what was found is cut from the text as it came, and what is not seen is shown by its number", () => {
  expect(pieces("앞 needle 뒤", [[2, 8]])).toEqual([
    { text: "앞 ", hit: false },
    { text: "needle", hit: true },
    { text: " 뒤", hit: false },
  ]);
  // The offsets are those of the text before a number takes the place of a character.
  expect(pieces("a\u202Eb needle", [[4, 10]])).toEqual([
    { text: "a\\u{202e}b ", hit: false },
    { text: "needle", hit: true },
  ]);
  expect(pieces("<b>x</b>", [[0, 3]])).toEqual([
    { text: "<b>", hit: true },
    { text: "x</b>", hit: false },
  ]);
  // A picture made of two is whole, also when only a part of it was found.
  expect(pieces("👩\u200D💻", [[0, 2]]).map(({ text }) => text)).toEqual(["👩", "\u200D💻"]);
  expect(inOneLine("한\n줄\u200B")).toBe("한 줄\\u{200b}");
});

test("places that are not in the text, or not in order, draw nothing twice", () => {
  const whole = (ranges: [number, number][]) =>
    pieces("abcdef", ranges)
      .map(({ text }) => text)
      .join("");
  for (const ranges of [
    [[4, 2]],
    [[-3, 2]],
    [[4, 99]],
    [[7, 9]],
    [
      [1, 4],
      [2, 5],
    ],
    [
      [3, 5],
      [0, 2],
    ],
  ] as [number, number][][])
    expect(whole(ranges), JSON.stringify(ranges)).toBe("abcdef");
  expect(pieces("abcdef", [[4, 99]]).at(-1)).toEqual({ text: "ef", hit: true });
});
