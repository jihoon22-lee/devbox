// Random Markdown with a fixed seed, for the tests. No raw HTML.
export function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const lines = [
  "",
  "",
  "",
  "글 한 줄",
  "**굵게(설명)**는 *기울임* [글][ref] 끝",
  "```",
  "```ts",
  "````",
  "~~~",
  "``` `x`",
  "  ```",
  "   ~~~",
  "  ```sh",
  "    ```",
  "- 항목",
  "- ",
  "-",
  "  - 안쪽",
  "  이어지는 줄",
  "    네 칸",
  "1. 하나",
  "2. 둘",
  "1.",
  "- [ ] 할 일",
  "- ```",
  "> 인용",
  "> ```",
  ">",
  "> > 깊은 인용",
  "> - 인용 안 목록",
  "# 제목",
  "###### 여섯",
  "===",
  "---",
  "* * *",
  "[ref]: https://example.com",
  '[other]: <a b> "제목"',
  "a | b",
  "--- | ---",
  "| a | b |",
  "|---|---|",
  "| 1 | 2 |",
  "|:-|-:|",
  "  | 들여 쓴 |",
  "- | -",
  "text | with pipe",
  "\t```",
  "\t- 탭",
  "-\t항목",
  "글\r",
  "```\r",
  "\r",
  "1) 괄호",
  "10. 열",
  "+ 더하기",
  "--",
  "=",
  "  - ",
  "  1.",
  "      여섯 칸",
  "> ",
  ">  - a",
  "- > 안 인용",
  "- # 안 제목",
  "- - -",
  "> ---",
  "> ===",
  "  ---",
  "  ===",
  "  > 들여 인용",
  "  [r]: /u",
  "[r]:",
  "/url",
  '"title"',
  "[x]: u extra",
  "\\| 탈출",
  "|",
  "| - |",
  ":-:|",
  "  # 들여 제목",
  "-     다섯",
  "1.     다섯",
  "    - 코드 목록",
  "`code | span`",
  "  | a |",
  "  |-|",
];

function table(next: () => number): string {
  const pipe = next() < 0.5;
  const rows = Array.from({ length: 195 + Math.floor(next() * 15) }, (_, row) =>
    pipe ? `| ${row} | **칸** |` : `${row} | 칸`,
  );
  // A long table ends at a blank line or at a block: see the case of its own for a plain line under it.
  const end = ["", "- 목록", "# 제목", "> 인용", "```"][Math.floor(next() * 5)] as string;
  return [pipe ? "| a | b |" : "a | b", pipe ? "|---|---|" : "--|--", ...rows, end, ""].join("\n");
}

/** `more` adds lines to draw from. */
export function document(next: () => number, more: string[] = []): string {
  const pool = more.length ? [...lines, ...more] : lines;
  const parts: string[] = [];
  const count = 1 + Math.floor(next() * 24);
  for (let i = 0; i < count; i++) {
    parts.push(next() < 0.004 ? table(next) : (pool[Math.floor(next() * pool.length)] as string));
  }
  return parts.join("\n") + (next() < 0.5 ? "\n" : "");
}
