import { expect, test } from "vitest";
import { calloutKind, calloutOn, readCallout } from "./callouts";

test.each<[string, ReturnType<typeof readCallout>]>([
  [" [!NOTE] 제목", { word: "NOTE", fold: "", title: "제목" }],
  ["[!note]", { word: "note", fold: "", title: "" }],
  [" [!TIP]- 접는 안내  ", { word: "TIP", fold: "-", title: "접는 안내" }],
  [" [!tip]+", { word: "tip", fold: "+", title: "" }],
  [" [!모름]\t**굵은** 글", { word: "모름", fold: "", title: "**굵은** 글" }],
  [` [!${"가".repeat(40)}]`, { word: "가".repeat(40), fold: "", title: "" }],
  [` [!${"가".repeat(41)}]`, null],
  // A link, a word without its end, and signs that are something else.
  [" [!NOTE](https://e.com)", null],
  [" [!]", null],
  [" [!두 말] 글", null],
  [" [!NOTE", null],
  [" [!NOTE]글", null],
  [" [!NOTE]-- 글", null],
  [" [NOTE] 글", null],
  [" 앞 [!NOTE] 글", null],
  // Code in the quote.
  ["     [!NOTE] 글", null],
])("%j", (text, want) => {
  expect(readCallout(text)).toEqual(want);
});

test.each<[string, string | null]>([
  ["> [!NOTE]- 제목", "[!NOTE]- "],
  ["   >[!NOTE]", "[!NOTE]"],
  [">  [!NOTE] 제목", " [!NOTE] "],
  [">     [!NOTE] 코드", null],
  [">  [!a[!b] 글", null],
  ["> > [!NOTE] 안쪽", null],
  ["    > [!NOTE] 코드", null],
  ["[!NOTE] 글", null],
])("the mark of %j is %j", (line, want) => {
  const found = calloutOn(line);
  expect(found && line.slice(found.from, found.to)).toBe(want);
});

test.each([
  ["note", "안내", "accent", "info"],
  ["info", "정보", "accent", "info"],
  ["abstract summary tldr", "요약", "accent", "info"],
  ["example", "예시", "accent", "info"],
  ["important", "중요", "accent", "info"],
  ["todo", "할 일", "accent", "check"],
  ["question help faq", "질문", "accent", "question"],
  ["tip hint", "팁", "ok", "info"],
  ["success check done", "완료", "ok", "check"],
  ["warning caution attention", "주의", "warn", "warning"],
  ["danger error", "위험", "danger", "stop"],
  ["bug", "버그", "danger", "stop"],
  ["failure fail missing", "실패", "danger", "stop"],
  ["quote cite", "인용", "muted", "quote"],
])("%s: %s", (words, label, tone, icon) => {
  for (const word of words.split(" ")) {
    expect(calloutKind(word)).toEqual({ label, tone, icon });
    expect(calloutKind(word.toUpperCase())).toEqual({ label, tone, icon });
  }
});

test("a word that is not known is its own name", () => {
  for (const word of ["모름", "Custom", "constructor", "__proto__"])
    expect(calloutKind(word)).toEqual({ label: word, tone: "accent", icon: "info" });
});
