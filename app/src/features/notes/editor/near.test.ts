import { highlightTree } from "@lezer/highlight";
import { expect, test } from "vitest";
import { codeStyle, fenceStyle } from "../../../ui/code/theme";
import { noteLanguage } from "../markdown/language";
import { nearSpans } from "./near";

const PIECE = [
  "# 제목 `코드` 끝",
  "문단 **굵은** [링크](https://a.b) <b>태그</b>\n이어진 줄",
  '- 항목\n  - 안쪽\n\n    ```json\n    {"a": [1, true, null]}\n    ```\n- [x] 끝',
  '> 인용\n> ```json\n> {"b": 2}\n> ```',
  "| 가 | 나 |\n| - | - |\n| 1 | `2` |",
  '<div class="x">\n  <i>글</i>\n</div>',
  "<!-- 주석 -->",
  '```json\n{"key": "value", "n": -1.5}\n```',
].join("\n\n");

test("the colours of any part are those of the whole, cut to it", async () => {
  const { language } = await noteLanguage();
  const text = `${PIECE}\n\n`.repeat(12);
  const tree = language.parser.parse(text);
  for (const style of [codeStyle, fenceStyle]) {
    for (let i = 0; i < 60; i++) {
      const from = Math.floor((text.length * i) / 60);
      const ranges = [
        { from, to: Math.min(text.length, from + 17 * (i % 13)) },
        { from: Math.min(text.length, from + 400), to: Math.min(text.length, from + 700) },
      ];
      const all: [number, number, string][] = [];
      for (const { from, to } of ranges)
        highlightTree(tree, style, (a, b, classes) => all.push([a, b, classes]), from, to);
      expect(nearSpans(tree, style, ranges)).toEqual(all);
    }
  }
});
