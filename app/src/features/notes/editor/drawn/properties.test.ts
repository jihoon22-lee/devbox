import { syntaxTree } from "@codemirror/language";
import { EditorState, Text } from "@codemirror/state";
import { expect, test } from "vitest";
import { lines } from "../../blocks/test-notes";
import { placed, start } from "../touch";
import { front, properties } from "./properties";

test.each<[string, [string, string][]]>([
  [
    "---⏎title: 가 나⏎tags: [하나, 둘]⏎---",
    [
      ["title", "가 나"],
      ["tags", "[하나, 둘]"],
    ],
  ],
  [
    "---⏎tags:⏎  - 하나⏎- 둘⏎날짜: 2026-12-25⏎---",
    [
      ["tags", "하나, 둘"],
      ["날짜", "2026-12-25"],
    ],
  ],
  ["---⏎주소: https://e.com:80/a⏎---", [["주소", "https://e.com:80/a"]]],
  ["---⏎빈 값:⏎---", [["빈 값", ""]]],
  // Nothing of it can be told.
  ["---⏎# 설명: 글⏎  안쪽: 글⏎- 값⏎글⏎---", []],
  ["---⏎---", []],
])("%j", (text, want) => {
  expect(properties(lines(text))).toEqual(want);
});

test.each([
  ["---⏎title: 가⏎---⏎", 1],
  ["---⏎title: 가⏎---", undefined],
])("%j is one line when another one is behind it", (note, count) => {
  const doc = Text.of(lines(note).split("\n"));
  const state = EditorState.create({ doc, selection: { anchor: start(doc) }, extensions: placed });
  const to = state.doc.line(3).to;
  const seen = {
    name: "FrontMatter",
    from: 0,
    to,
    text: state.sliceDoc(0, to),
    node: syntaxTree(state).topNode,
    shift: 0,
  };
  expect(front.draw(state, seen)?.length).toBe(count);
});
