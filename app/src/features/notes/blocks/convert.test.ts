import { describe, expect, test } from "vitest";
import { type BlockKind, convert, kindsFor } from "./convert";
import { after, blockIn, open } from "./test-notes";

const run = (marked: string, to: BlockKind) => {
  const state = open(marked);
  return after(state, convert(state, blockIn(state), to));
};
const kinds = (marked: string) => {
  const state = open(marked);
  return kindsFor(state, blockIn(state)).join(" ");
};
const HEADINGS = "h1 h2 h3 h4 h5 h6";

describe("what a block can be", () => {
  test.each([
    ["text", "¦글⏎", `${HEADINGS} bullet number task quote callout code`],
    ["text of two lines is no heading", "¦글⏎줄⏎", "bullet number task quote callout code"],
    ["a heading", "## 제¦목⏎", "text h1 h3 h4 h5 h6 bullet number task quote callout"],
    ["an item of one line", "- 가⏎- ¦나⏎", `text ${HEADINGS} number task quote callout`],
    ["an item with something under it", "- ¦가⏎  - 나⏎", "number task"],
    ["an item of more lines", "1. ¦가⏎   나⏎", "bullet task"],
    ["a nested item", "- 가⏎  - [ ] ¦나⏎", "bullet number"],
    ["an item with blanks on a line of its code", "1. ¦가⏎   ```⏎   a⏎       ⏎   b⏎   ```⏎", "bullet task"],
    [
      "an item that Devbox writes",
      "<!-- devbox:summary:pc -->⏎- 가⏎- ¦나⏎<!-- /devbox:summary -->⏎",
      `text ${HEADINGS} number task quote callout`,
    ],
    ["an item that begins with code", "- ```⏎  ¦가⏎  ```⏎", "number"],
    ["a quote with one paragraph", "> ¦인용⏎> 둘⏎", "text"],
    ["a quote with more in it", "> ¦인용⏎>⏎> 둘⏎", ""],
    ["a table", "| ¦a |⏎|---|⏎", ""],
    ["code", "```⏎코¦드⏎```⏎", ""],
    ["a diagram", "```mermaid⏎gra¦ph⏎```⏎", ""],
    ["an underlined heading", "제¦목⏎===⏎", ""],
    ["a line across", "글⏎⏎--¦-⏎", ""],
    ["a callout", "> [!TIP] ¦제목⏎> 글⏎", ""],
    ["a footnote", "[^1]: 설¦명 글⏎", ""],
    ["a picture", "![그¦림](a.png)⏎", ""],
    ["pictures", "![그¦림](a.png)⏎![둘](b.png) ![셋](c.png)⏎", ""],
    ["text with a picture", "¦앞 ![그림](a.png)⏎", `${HEADINGS} bullet number task quote callout code`],
    ["HTML", "<di¦v>⏎글⏎</div>⏎", ""],
    ["a database", "```devbox-db⏎¦a⏎```⏎", ""],
    ["the front matter", "---⏎¦a: 1⏎---⏎글⏎", ""],
    ["a heading that would be an item without its mark", "# 1. ¦항목⏎", "h2 h3 h4 h5 h6 task"],
  ])("%s", (_, marked, want) => {
    expect(kinds(marked)).toBe(want);
  });
});

describe("text", () => {
  test.each<[string, string, BlockKind, string]>([
    ["a heading", "¦글⏎", "h2", "## ¦글⏎"],
    ["an item", "첫¦ 줄⏎둘째 줄⏎", "bullet", "- 첫¦ 줄⏎  둘째 줄⏎"],
    ["an item with a number", "첫 줄⏎둘¦째 줄⏎", "number", "1. 첫 줄⏎   둘¦째 줄⏎"],
    ["a task", "첫 줄¦⏎둘째 줄⏎", "task", "- [ ] 첫 줄¦⏎  둘째 줄⏎"],
    ["a quote", "첫 줄  ⏎둘째 줄¦⏎", "quote", "> 첫 줄  ⏎> 둘째 줄¦⏎"],
    ["a callout", "첫 줄⏎¦둘째 줄⏎", "callout", "> [!NOTE]⏎> 첫 줄⏎> ¦둘째 줄⏎"],
    ["code", "¦글⏎", "code", "```⏎¦글⏎```⏎"],
    ["code around code", "앞 ````코드```` ¦뒤⏎", "code", "`````⏎앞 ````코드```` ¦뒤⏎`````⏎"],
    ["an item of the list above it", "3. 가⏎4. 나⏎⏎¦글⏎", "number", "3. 가⏎4. 나⏎⏎5. ¦글⏎"],
    ["with the bullet of the list below it", "¦글⏎⏎* 가⏎", "task", "* [ ] ¦글⏎⏎* 가⏎"],
    ["right above a list with numbers", "¦글⏎1. 가⏎2. 나⏎", "number", "1. ¦글⏎2. 가⏎3. 나⏎"],
    ["a quote right below another one", "> 가⏎⏎¦글⏎", "quote", "> 가⏎⏎> ¦글⏎"],
    ["text", "¦글⏎", "text", "still"],
    ["a heading of two lines", "¦글⏎줄⏎", "h1", "differs"],
  ])("becomes %s", (_, marked, to, want) => {
    expect(run(marked, to)).toBe(want);
  });
});

describe("a heading or a quote", () => {
  test.each<[string, string, BlockKind, string]>([
    ["with marks on both sides", "글⏎⏎## 제¦목 ##⏎", "text", "글⏎⏎제¦목⏎"],
    ["right between two texts", "글⏎# 제¦목⏎끝⏎", "text", "글⏎⏎제¦목⏎⏎끝⏎"],
    ["to another level", "# 제목¦⏎글⏎", "h3", "### 제목¦⏎글⏎"],
    ["to an item", "# ¦제목⏎", "bullet", "- ¦제목⏎"],
    ["with `#` in its text", "# C# ¦책⏎", "text", "C# ¦책⏎"],
    ["to what would be an item", "# 1. ¦항목⏎", "text", "differs"],
    ["to code", "# ¦제목⏎", "code", "differs"],
    ["of two lines", "> 첫 줄  ⏎>둘째¦ 줄⏎", "text", "첫 줄  ⏎둘째¦ 줄⏎"],
    ["of two lines, one without a mark", "> 첫 줄⏎둘째¦ 줄⏎", "text", "첫 줄⏎둘째¦ 줄⏎"],
  ])("%s", (_, marked, to, want) => {
    expect(run(marked, to)).toBe(want);
  });
});

describe("an item", () => {
  test.each<[string, string, BlockKind, string]>([
    ["leaves a list with numbers", "1. 가⏎2. ¦나⏎3. 다⏎", "bullet", "1. 가⏎- ¦나⏎1. 다⏎"],
    ["gets a box", "- 가⏎- 나¦⏎", "task", "- 가⏎- [ ] 나¦⏎"],
    ["loses it", "- [x] ¦가⏎- 나⏎", "bullet", "- ¦가⏎- 나⏎"],
    ["gets a box for its number", "1. ¦가⏎   - 안⏎", "task", "- [ ] ¦가⏎  - 안⏎"],
    ["loses the box, and has a number then", "* 가⏎* [ ] ¦나⏎  글⏎", "number", "* 가⏎1. ¦나⏎   글⏎"],
    ["goes on the list above", "1. 가⏎2. 나⏎- ¦다⏎", "number", "1. 가⏎2. 나⏎3. ¦다⏎"],
    ["and the list below goes on", "- 가⏎- ¦나⏎1. 다⏎2. 라⏎", "number", "- 가⏎1. ¦나⏎2. 다⏎3. 라⏎"],
    ["has the bullet of the list beside it", "* 가⏎1. ¦나⏎", "bullet", "* 가⏎* ¦나⏎"],
    ["keeps its number with a box", "1. [ ] ¦가⏎", "number", "1. ¦가⏎"],
    [
      "nested, with more lines and code",
      "- 가⏎  - ¦나⏎    ```⏎    a⏎    ```⏎",
      "number",
      "- 가⏎  1. ¦나⏎     ```⏎     a⏎     ```⏎",
    ],
    ["indented", "  1. 가⏎  2. ¦나⏎", "task", "  1. 가⏎  - [ ] ¦나⏎"],
    ["without a text", "- 가⏎- ¦⏎", "task", "- 가⏎- [ ] ¦⏎"],
    ["and back", "- 가⏎- [ ] ¦⏎", "bullet", "- 가⏎- ¦⏎"],
    // A box with nothing behind it is a text.
    ["with `[ ]` for its text", "- ¦[ ]⏎", "number", "1. ¦[ ]⏎"],
    ["with it to a task", "- ¦[ ]⏎", "task", "- [ ] ¦[ ]⏎"],
    ["with it to text", "- ¦[ ]⏎", "text", "¦[ ]⏎"],
    [
      "under a wide number, with blanks in its code",
      "100. ¦가⏎     ```⏎     a⏎    ⏎     ```⏎",
      "bullet",
      "- ¦가⏎  ```⏎  a⏎ ⏎  ```⏎",
    ],
    ["to text parts the list", "- 가⏎- ¦나⏎- 다⏎", "text", "- 가⏎⏎¦나⏎⏎- 다⏎"],
    ["the numbers behind it begin again", "1. 가⏎2. ¦나⏎3. 다⏎", "text", "1. 가⏎⏎¦나⏎⏎1. 다⏎"],
    ["a task to a heading", "- [ ] ¦가⏎", "h1", "# ¦가⏎"],
    ["to a callout", "글⏎⏎- ¦가⏎", "callout", "글⏎⏎> [!NOTE]⏎> ¦가⏎"],
    ["right below a text", "글⏎- ¦가⏎", "text", "글⏎⏎¦가⏎"],
    ["with something under it to text", "- ¦가⏎  - 나⏎", "text", "differs"],
    ["to code", "- ¦가⏎", "code", "differs"],
  ])("%s", (_, marked, to, want) => {
    expect(run(marked, to)).toBe(want);
  });
});
