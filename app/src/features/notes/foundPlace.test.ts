import { SearchQuery } from "@codemirror/search";
import { Text } from "@codemirror/state";
import { expect, test } from "vitest";
import { findText, foundRange } from "./foundPlace";

const doc = (text: string) => Text.of(text.split("\n"));

test("only the original UTF-16 position can match", () => {
  const found = { atUtf16: 2, text: "본문" };
  expect(foundRange(doc("첫 본문"), found)).toEqual({ from: 2, to: 4 });
  expect(foundRange(doc("새첫 본문"), found)).toBeUndefined();
  expect(foundRange(doc("첫 본"), found)).toBeUndefined();
});

test("combining marks, emoji and line breaks count as in the editor", () => {
  const text = "글\n😀e\u0301";
  expect(foundRange(doc("e\u0301😀" + text + "😀"), { atUtf16: 4, text })).toEqual({ from: 4, to: 10 });
});

test.each([
  ["C:\\new\\tools", "C:\\\\new\\\\tools"],
  ["첫 줄\n둘째 줄", "첫 줄\\n둘째 줄"],
])("the find field searches for %j literally", (text, field) => {
  expect(findText(text)).toBe(field);
  const query = new SearchQuery({ search: findText(text) });
  expect(query.getCursor(doc("앞" + text)).next().value).toMatchObject({ from: 1, to: 1 + text.length });
});
