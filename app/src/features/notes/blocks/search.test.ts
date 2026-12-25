import { expect, test } from "vitest";
import { hangulSteps } from "../../../../e2e/hangul";
import { blockEntries } from "./entries";
import { searchEntries } from "./search";

const found = (query: string) => searchEntries(query).map(({ id }) => id);
const HEADINGS = ["h1", "h2", "h3", "h4", "h5", "h6"];

test("without a word all blocks are there in the order of the list", () => {
  expect(found("")).toEqual(blockEntries.map(({ id }) => id));
  expect(blockEntries.map(({ name }) => name)).toEqual([
    "본문",
    "제목 1단계",
    "제목 2단계",
    "제목 3단계",
    "글머리표",
    "순서 있는 목록",
    "할 일",
    "인용",
    "안내",
    "접는 안내",
    "표",
    "데이터베이스",
    "코드",
    "다이어그램",
    "구분선",
    "제목 4단계",
    "제목 5단계",
    "제목 6단계",
  ]);
});

test.each<[string, string[]]>([
  ["ㅍ", ["table", "database"]],
  ["표", ["table", "database"]],
  // By its name first, then by a word to look for.
  ["목록", ["number", "bullet"]],
  ["제목2", ["h2"]],
  ["제목 2", ["h2"]],
  ["ㅈ", ["h1", "h2", "h3", "fold", "h4", "h5", "h6", "rule"]],
  ["부", []],
  ["구부", ["rule"]],
  ["H2", ["h2"]],
  ["heading", HEADINGS],
  ["토글", ["fold"]],
  ["안내", ["callout", "fold"]],
  // From the start of a word only.
  ["머리표", []],
  ["2단계", ["h2"]],
  ["없는말", []],
  ["usr", []],
])("%s", (query, ids) => expect(found(query)).toEqual(ids));

/** What stands in the text after each key, a syllable that is composed among it. */
function typed(text: string): string[] {
  let before = "";
  return hangulSteps(text).map(({ commit, preview, plain }) => {
    before += commit + plain;
    return before + preview;
  });
}

test.each(blockEntries.map(({ id, name }) => [name, id]))("%s stays in the list at each key", (name, id) => {
  for (const query of typed(name.replaceAll(" ", ""))) expect(found(query), query).toContain(id);
});
