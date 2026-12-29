import { afterEach, expect, it, vi } from "vitest";
import { parser } from "./parser";
import { plainText, preview } from "./plain";
import { read } from "./read";

afterEach(() => vi.restoreAllMocks());

it("reads an answer without its marks, on one line", () => {
  const answer = "## 결과\n\n- **하나**를 고쳤습니다\n- `a.ts`\n\n```ts\nlet a;\n```\n끝";
  expect(plainText(answer, 300)).toBe("결과 하나를 고쳤습니다 a.ts 코드 블록 끝");
});

it("numbers a short ordered list inside a preview but leaves the spoken summary and bullets alone", () => {
  const ordered = "7) 하나\n1) 둘";
  expect(preview(read(ordered, false).chunks[0]!)?.text).toBe("7. 하나\n8. 둘");
  expect(plainText(ordered, 300)).toBe("하나 둘");
  const bullets = read("- 항목\n".repeat(41), false);
  expect(preview(bullets.chunks[0]!)?.text).toBe(Array(40).fill("항목").join("\n"));
});

it("keeps a long nested ordered list in a searchable preview with its own numbering", () => {
  const items = Array.from({ length: 120 }, (_, i) => `  ${i ? 1 : 98}) **하위** ${i}`).join("\n");
  const nested = read("- 상위\n\n" + items, false);
  const text = preview(nested.chunks[0]!)?.text;
  expect(text).toContain("상위");
  expect(text).toContain("98. 하위 0");
  expect(text).toContain("100. 하위 2");
  expect(text).toContain("217. 하위 119");
});

it("reads a table by its cells", () => {
  expect(plainText("| a | b |\n|---|---|\n| 1 | 2 |", 300)).toBe("a, b 1, 2");
});

it("reads the name of a link, what an image shows and whether a task is done", () => {
  const links = "[문서](https://a.test/x)와 [둘][r], ![**그림**](a.png) ![](b.png)\n\n[r]: https://b.test";
  expect(plainText(links, 300)).toBe("문서와 둘, 이미지: 그림 이미지");
  expect(plainText("- [x] 하나\n- [ ] 둘", 300)).toBe("끝남 하나 안 끝남 둘");
});

it("reads what is no mark as it is", () => {
  expect(plainText("a\\*b &amp; list[0] <br> https://a.test  \n1. 끝", 300)).toBe(
    "a*b & list[0] <br> https://a.test 끝",
  );
});

it("cuts a long text between two words", () => {
  const told = plainText(`${"가나 ".repeat(100)}다`, 300);
  expect(`${"가나 ".repeat(100)}다`).toHaveLength(301);
  expect(told).toBe(`${"가나 ".repeat(99)}가나 …`);
  // One word that has no place to cut is cut where the room ends, not between the halves of a character.
  expect(plainText(`${"가".repeat(299)}😀나`, 300)).toBe(`${"가".repeat(299)} …`);
});

it("reads only the beginning of a very long answer", () => {
  const parse = vi.spyOn(parser, "startParse");
  const told = plainText("가나 ".repeat(2 ** 20 / 3), 300);
  expect(told).toHaveLength(301);
  expect(parse.mock.calls.map(([input]) => input.length)).toEqual([4096]);
  // What comes after the part that was read is not kept back.
  expect(plainText(`\`\`\`\n${"let a;\n".repeat(1000)}\`\`\`\n끝`, 300)).toBe("코드 블록 …");
});

it("does not go deeper than an answer is drawn", () => {
  expect(() => plainText(`${"> ".repeat(2000)}끝`, 300)).not.toThrow();
  expect(() => plainText(`${"- ".repeat(2000)}끝`, 300)).not.toThrow();
  expect(() => plainText(`${"> - ".repeat(1000)}끝`, 300)).not.toThrow();
  expect(plainText(`${"> ".repeat(10)}끝`, 300)).toBe("끝");
});
