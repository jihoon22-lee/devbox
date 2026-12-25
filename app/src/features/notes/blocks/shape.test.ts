import { Text } from "@codemirror/state";
import { expect, test } from "vitest";
import { noteParser } from "../markdown/language";
import { clashes, entries, joined, type Shape, shape } from "./shape";
import { lines, neighbours } from "./test-notes";
import { blocksOf } from "./unit";

const { blocks, joined: together } = neighbours;
const names = Object.keys(blocks);

/** Whether the editor begins a block at the first line of `below`, right under `above`. */
function begins(above: string, below: string): boolean {
  const text = `${above}\n${below}\n`;
  const own = [...blocksOf(Text.of(text.split("\n")), noteParser.parse(text).topNode.firstChild)];
  return own.some(({ from }) => from === above.length + 1);
}

test("where the editor begins a block and the daemon does not is a clash, and nowhere else", () => {
  const found: Record<string, number> = {};
  const wanted: Record<string, number> = {};
  for (const above of names)
    for (const below of names) {
      const [upper = "", lower = ""] = [blocks[above], blocks[below]];
      found[`${above} + ${below}`] = clashes(`${upper}\n${lower}\n`);
      wanted[`${above} + ${below}`] = together[above]?.includes(below) && begins(upper, lower) ? 1 : 0;
    }
  expect(Object.keys(found)).toHaveLength(196);
  expect(found).toEqual(wanted);
  expect(Object.keys(found).filter((pair) => found[pair])).toEqual(
    ["bullets", "numbers", "fromTwo", "task", "quote", "callout", "footnote"].map((above) => `${above} + table`),
  );
});

test("a blank line between them makes no clash", () => {
  for (const above of names)
    for (const below of names) expect(clashes(`${blocks[above]}\n\n${blocks[below]}\n`), `${above} + ${below}`).toBe(0);
});

test.each([
  ["- 가⏎  | a |⏎  |---|", 0],
  ["- 가⏎  - 나⏎  | a |⏎  |---|", 1],
  ["> - 가⏎> | a |⏎> |---|", 1],
  ["> - 가⏎>⏎> | a |⏎> |---|", 0],
  ["1. 가⏎   2. 나", 1],
  ["1. 가⏎   1. 나", 0],
  ["1. 가⏎⏎   2. 나", 0],
  ["1. [ ] 가⏎   2. 나", 1],
  ["1. - 가⏎   2) 나", 0],
  ["글⏎2. 나", 0],
  // Below a text a mark without one underlines it, or is a part of it.
  ["- 글⏎  - ", 1],
  ["- 글⏎  -⏎    나", 1],
  ["- 글⏎  * ⏎  - 나", 1],
  ["- [ ] 글⏎  -⏎  - 나", 1],
  ["1. 글⏎   1. ⏎   2. 나", 1],
  // At the top level it does so for the editor too.
  ["글⏎- ", 0],
  ["- 글⏎⏎  - ⏎  - 나", 0],
  ["- 글⏎  - 나⏎  - ", 0],
  ["- > 글⏎  - ⏎  - 나", 0],
  ["- 글⏎  - [ ]", 0],
  ["- 글⏎  - - ", 0],
])("%s has %i", (text, count) => {
  expect(clashes(lines(text))).toBe(count);
});

test("but for one item without a text", () => {
  const text = lines("- 글⏎  - ⏎- 글⏎  - ");
  expect([-1, 4, 13].map((at) => clashes(text, at))).toEqual([2, 1, 1]);
});

const paragraph = (text: string): Shape => ["Paragraph", text];

test("marks, numbers and indentation are no part of a shape", () => {
  const same = (one: string, other: string) =>
    expect(shape(lines(one)), `${one} and ${other}`).toEqual(shape(lines(other)));
  same("- 가⏎  - 나", "* 가⏎⇥+ 나");
  same("9. 가⏎   글", "10. 가⏎    글");
  same("## 제목 ##", "##   제목");
  same("- 가⏎  ```⏎  코⏎    드⏎  ```", "-   가⏎    ```⏎    코⏎      드⏎    ```");
  same("- ```⏎⇥코드⏎  ```", "-  ```⏎     코드⏎   ```");
  same("> 가⏎> 나", ">가⏎>   나");
  expect(shape("가\n나\n\n# 제목 #\n")).toEqual(["Document", paragraph("가\n나"), ["ATXHeading1", "제목"]]);
  const code = shape(lines("- ```⏎  코⏎    드⏎  ```"));
  expect(code).toEqual(["Document", ["BulletList", ["ListItem", ["FencedCode", "```\n코\n  드\n```"]]]]);
});

test("what is read otherwise has another shape", () => {
  const other = (one: string, two: string) =>
    expect(shape(lines(one)), `${one} and ${two}`).not.toEqual(shape(lines(two)));
  other("# 가", "## 가");
  other("- 가", "1. 가");
  other("- 가⏎- 나", "- 가⏎  - 나");
  other("- 가⏎- 나", "- 가⏎⏎- 나");
  other("```⏎가⏎```", "```⏎  가⏎```");
  other("- [ ] 가", "- [x] 가");
});

test("a footnote is one block to its end", () => {
  const kinds = (text: string) =>
    shape(lines(text))
      .slice(1)
      .map(([name]) => name);
  expect(kinds("[^1]: 설명")).toEqual(["Footnote"]);
  expect(kinds("[^1]: 설명⏎이어진 줄⏎⏎    둘째⏎⏎    셋째⏎게으른 줄⏎⏎끝")).toEqual(["Footnote", "Paragraph"]);
  expect(kinds("[^1]: 하나⏎[^2]: 둘")).toEqual(["Footnote", "Footnote"]);
  expect(kinds("[^1]: 하나의 글⏎[^2]: 둘의 글")).toEqual(["Footnote", "Footnote"]);
  expect(kinds("글⏎[^1]: 설명의 글⏎⏎    둘째")).toEqual(["Paragraph", "Footnote"]);
  expect(kinds("[^1]: 설명⏎글⏎---⏎⏎끝")).toEqual(["Footnote", "Paragraph"]);
  expect(kinds("[^1]: 설명⏎- 가")).toEqual(["Footnote", "BulletList"]);
  expect(kinds("[^1]: 설명⏎⏎글⏎⏎    코드")).toEqual(["Footnote", "Paragraph", "CodeBlock"]);
  expect(kinds("[링크]: /url⏎⏎    코드")).toEqual(["LinkReference", "CodeBlock"]);
});

test("lists of one kind that meet are one list, tight or loose", () => {
  const item = (text: string): Shape => ["ListItem", paragraph(text)];
  const loose = shape("- 가\n\n- 나\n");
  expect(loose).not.toEqual(["Document", ["BulletList", item("가"), item("나")]]);
  expect(joined(loose)).toEqual(["Document", ["BulletList", item("가"), item("나")]]);
  expect(joined(shape("- 가\n\n* 나\n"))).toEqual(joined(loose));
  expect(joined(shape("- 가\n\n1. 나\n"))).toEqual([
    "Document",
    ["BulletList", item("가")],
    ["OrderedList", item("나")],
  ]);
  const inner = joined([
    "Document",
    ["BulletList", ["ListItem", ["OrderedList", item("가")], ["OrderedList", item("나")]]],
  ]);
  expect(inner).toEqual(["Document", ["BulletList", ["ListItem", ["OrderedList", item("가"), item("나")]]]]);
});

test("entries name each item and block with its depth, its list and its own text", () => {
  const own = (...texts: string[]) => JSON.stringify(texts.map(paragraph));
  expect(entries(lines("글⏎⏎- 가⏎⏎  둘째⏎  1. 나⏎     - 다⏎- 라⏎"))).toEqual([
    [0, "", JSON.stringify(paragraph("글"))],
    [0, "-", own("가", "둘째")],
    [1, "1", own("나")],
    [2, "-", own("다")],
    [0, "-", own("라")],
  ]);
});
