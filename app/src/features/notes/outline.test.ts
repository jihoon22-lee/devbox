import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { markdownLanguage } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { bodyOf, findHeading, headings, headingsWithin } from "./outline";

const awkward = (name: string) =>
  readFileSync(resolve(__dirname, "../../../../crates/notes/tests/fixtures/awkward", name), "utf8");
function list(text: string) {
  const state = EditorState.create({ doc: text });
  return headings(state, markdownLanguage.parser.parse(state.doc.toString()));
}
const texts = (text: string) => list(text).map((heading) => heading.text);

test("front matter is not a heading, closed or not", () => {
  expect(texts(awkward("front.md"))).toEqual([]);
  expect(texts(awkward("empty.md"))).toEqual([]);
  expect(texts("---")).toEqual([]);
  expect(texts("---\ntitle: x\n---\n\n# 본문\n")).toEqual(["본문"]);
  // Never closed: what follows is the body, underlined heading and all.
  expect(texts(awkward("front-open.md"))).toEqual([]);
  expect(texts("---\ntitle: x\n\n제목\n===\n")).toEqual(["제목"]);
});

test("levels and positions of top-level headings in order", () => {
  expect(list("# 하나\n\n  ## 둘 ##\n\n셋\n===\n")).toEqual([
    { level: 1, text: "하나", at: 0 },
    { level: 2, text: "둘", at: 8 },
    { level: 1, text: "셋", at: 17 },
  ]);
});

test("a # in a fence, a quote or a list is not counted", () => {
  expect(texts("```\n# 코드\n```\n\n> # 인용\n\n- # 항목\n\n    # 들여 쓴 코드\n\n## 진짜\n")).toEqual(["진짜"]);
});

test("the text has no formatting marks", () => {
  expect(texts("## **굵은** _기운_ `a*b` [링크](x.md) ![그림](y.png) \\# <b>태그</b>\n")).toEqual([
    "굵은 기운 a*b 링크 그림 # 태그",
  ]);
  expect(texts("## [[노트]] [[다른|이름]] [[빈|]] `[[코드]]` [2] ![[끼움]]\n")).toEqual([
    "노트 이름 빈 [[코드]] [2] ![[끼움]]",
  ]);
});

test("equal headings have their own places and GitHub names", () => {
  const found = list("## 준비\n\n## 준비\n\n## 준비\n\n## 설치 방법\n\n## Hello, World!\n");
  expect(new Set(found.slice(0, 3).map((heading) => heading.at)).size).toBe(3);
  expect(findHeading(found, "준비")).toBe(found[0]);
  expect(findHeading(found, "준비-1")).toBe(found[1]);
  expect(findHeading(found, "준비-2")).toBe(found[2]);
  expect(findHeading(found, "설치-방법")).toBe(found[3]);
  expect(findHeading(found, "설치   방법")).toBe(found[3]);
  expect(findHeading(found, "hello, world!")).toBe(found[4]);
  expect(findHeading(found, "hello-world")).toBe(found[4]);
  expect(findHeading(found, "없음")).toBe(undefined);
});

test.each(["```", "<!--"])("a block left open in the front matter swallows no heading: %s", (open) => {
  const text = `---\n${open}\n---\n\n# 본문\n\n## **둘**\n`;
  const state = EditorState.create({ doc: text });
  expect(headingsWithin(bodyOf(state), 1000)).toEqual([
    { level: 1, text: "본문", at: text.indexOf("# 본문") },
    { level: 2, text: "둘", at: text.indexOf("## **둘**") },
  ]);
});
