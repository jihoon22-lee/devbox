import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "vitest";
import { noteLanguage, noteParser } from "./language";

const awkward = (name: string) =>
  readFileSync(resolve(__dirname, "../../../../../crates/notes/tests/fixtures/awkward", name), "utf8");

/** The nodes of these names with their text. */
function nodes(text: string, names: RegExp): string[] {
  const found: string[] = [];
  noteParser.parse(text).iterate({
    enter: (node) => {
      if (names.test(node.name)) found.push(`${node.name} ${text.slice(node.from, node.to)}`);
    },
  });
  return found;
}
/** The blocks at the top, with the items of a list. */
function blocks(text: string): string[] {
  const found: string[] = [];
  for (let node = noteParser.parse(text).topNode.firstChild; node; node = node.nextSibling)
    found.push(`${node.name}${"*".repeat(node.getChildren("ListItem").length)}`);
  return found;
}
/** The wiki links that are none of a written link's text. */
function wikiLinks(text: string): string[] {
  const found: string[] = [];
  noteParser.parse(text).iterate({
    enter: (node) => {
      if (node.name === "WikiLink") found.push(text.slice(node.from, node.to));
      return node.name !== "Link";
    },
  });
  return found;
}

test("tables, tasks and struck text are read; what the daemon leaves as text is not", () => {
  expect(blocks("| 가 | 나 |\n| - | - |\n| 1 | 2 |\n")).toEqual(["Table"]);
  expect(nodes("- [ ] 일\n- [x] 끝", /^TaskMarker$/)).toEqual(["TaskMarker [ ]", "TaskMarker [x]"]);
  expect(nodes("H~2~O x^2^ :smile: ~하나~ ~~둘~~", /./).slice(2)).toEqual([
    "Strikethrough ~~둘~~",
    "StrikethroughMark ~~",
    "StrikethroughMark ~~",
  ]);
});

test("a wiki link hides its name behind the alias", () => {
  const read = (text: string) => nodes(text, /^(WikiLink|WikiLinkMark|Link|URL|Image)$/);
  expect(read("글 [[노트]] 뒤")).toEqual(["WikiLink [[노트]]", "WikiLinkMark [[", "WikiLinkMark ]]"]);
  expect(read("[[노트|이름]]")).toEqual(["WikiLink [[노트|이름]]", "WikiLinkMark [[노트|", "WikiLinkMark ]]"]);
  // An alias without a name reads as the note.
  expect(read("[[노트| ]]")).toEqual(["WikiLink [[노트| ]]", "WikiLinkMark [[", "WikiLinkMark | ]]"]);
});

test.each([
  ["an embed", "![[그림]]"],
  ["over a line break", "[[노\n트]]"],
  ["brackets inside", "[[노[1]트]]"],
  ["escaped", "\\[[노트]]"],
  ["code", "`[[노트]]`"],
  ["no name", "[[ ]] [[ |이름]]"],
  ["a name the index cannot read", "[[../밖]] [[C:\\밖]] [[/밖]]"],
  ["the alias of a table's cell", "[[노트\\|이름]]"],
])("not a wiki link: %s", (_, text) => {
  expect(wikiLinks(text)).toEqual([]);
});

test("a Markdown link that is written out wins over a wiki link, as the daemon reads it", () => {
  const link = (text: string) => nodes(text, /^(WikiLink|Link|URL)$/);
  for (const url of ["https://a.b/c", "HTTP://a.b/c_(d)", "devbox:run/abc"])
    expect(link(`[[1]](${url}) 뒤`)).toEqual([`Link [[1]](${url})`, `URL ${url}`]);
  expect(link('[[1]](<https://a.b/c d> "제목")')).toEqual([
    'Link [[1]](<https://a.b/c d> "제목")',
    "URL <https://a.b/c d>",
  ]);
  expect(nodes("[[1]](https://a.b)", /^LinkMark$/)).toEqual(["LinkMark [", "LinkMark ]", "LinkMark (", "LinkMark )"]);
  // Any other target is left as the parser reads it: no wiki link.
  expect(wikiLinks("[[노트]](x.md) [[노트]]()")).toEqual([]);
  // What is no target is text behind a wiki link.
  expect(wikiLinks("[[노트]](그 노트 참고) [[노트]](")).toEqual(["[[노트]]", "[[노트]]"]);
  expect(wikiLinks("[보통 [[안쪽]] 링크](x.md)")).toEqual([]);
});

test("the wiki links of links.md are those the daemon draws, and the one with a definition", () => {
  // `wiki_links_follow_the_index` in reading_tests.rs.
  const drawn = [
    "[[노트]]",
    "[[노트|이름]]",
    "[[노트#제목]]",
    "[[#같은 노트]]",
    "[[노트|**굵은** 이름]]",
    "[[빈 이름|]]",
    "[[표]]",
  ];
  const defined = "[[2]]";
  expect(wikiLinks(awkward("links.md")).filter((link) => link !== defined)).toEqual(drawn);
  expect(wikiLinks(awkward("links.md"))).toContain(defined);
});

test("a line outside a list that starts with a list mark begins a new item, whatever its number", () => {
  expect(blocks("1. 첫째\n- 설명\n2. 둘째")).toEqual(["OrderedList*", "BulletList*", "OrderedList*"]);
  expect(blocks("> 인용\n2. 둘째")).toEqual(["Blockquote", "OrderedList*"]);
  expect(blocks("- 글\n이어진 글")).toEqual(["BulletList*"]);
  expect(blocks("문단\n2. 글")).toEqual(["Paragraph"]);
});

test("the editor's language reads the same, and code in fences besides", async () => {
  const { language } = await noteLanguage();
  const text = awkward("links.md");
  expect(language.parser.parse(text).toString()).toBe(noteParser.parse(text).toString());
  expect(language.name).toBe("markdown");
  expect((await noteLanguage()).language).toBe(language);
});
