import { EditorState } from "@codemirror/state";
import { describe, expect, test } from "vitest";
import { duplicate, move, moveTo, remove } from "./move";
import { after, blockIn, inLine, lines, open } from "./test-notes";
import { siblings, type Unit, unitAt } from "./unit";

type Command = (state: EditorState, unit: Unit) => ReturnType<typeof move>;
const up: Command = (state, unit) => move(state, unit, -1);
const down: Command = (state, unit) => move(state, unit, 1);
/** In front of the block with this text; without one to the end. */
const to =
  (text?: string): Command =>
  (state, unit) =>
    moveTo(state, unit, text === undefined ? null : blockIn(state, text));
const run = (marked: string, command: Command) => {
  const state = open(marked);
  return after(state, command(state, blockIn(state)));
};

const TABLE = "| a |⏎|---|⏎";

describe("moving", () => {
  test.each<[string, string, Command, string]>([
    ["the blank lines between two stay where they are", "하¦나⏎⏎⏎⏎둘⏎⏎셋⏎", down, "둘⏎⏎⏎⏎하¦나⏎⏎셋⏎"],
    ["no line break at the end", "하나⏎⏎둘¦", up, "둘¦⏎⏎하나"],
    ["a heading right above text", "# 제¦목⏎본문⏎", down, "본문⏎# 제¦목⏎"],
    ["a table over text gets a blank line", `문단⏎${TABLE}| ¦1 |⏎`, up, `${TABLE}| ¦1 |⏎⏎문단⏎`],
    ["an item goes with its children", "- ¦가⏎  - 나⏎  - 다⏎- 라", down, "- 라⏎- ¦가⏎  - 나⏎  - 다"],
    ["a nested item stops at the end of its list", "- 가⏎  - 나⏎  - ¦다⏎- 라", down, "still"],
    ["a nested item stops at the start of its list", "- 가⏎  - ¦나⏎  - 다⏎- 라", up, "still"],
    ["numbers stay in their places", "1. 가⏎2. 나¦⏎3. 다", up, "1. 나¦⏎2. 가⏎3. 다"],
    ["a wider number pushes what is under it", "9. ¦가⏎   - 안⏎10. 나", down, "9. 나⏎10. ¦가⏎    - 안"],
    ["and a narrower one pulls it back", "9. 가⏎10. 나⏎    - ¦안⏎    글", up, "still"],
    ["a list over a table", `¦${TABLE}> 인용⏎`, down, `> 인용⏎⏎¦${TABLE}`],
    ["far, before another item", "1. ¦가⏎2. 나⏎3. 다⏎4. 라⏎", to("라"), "1. 나⏎2. 다⏎3. ¦가⏎4. 라⏎"],
  ])("%s", (_, marked, command, want) => {
    expect(run(marked, command)).toBe(want);
  });

  test.each<[string, string, Command, string]>([
    ["a paragraph with several lines", "가⏎¦나⏎⏎다", down, "다⏎⏎가⏎¦나"],
    ["the cursor at the end of the text", "가¦⏎⏎나⏎", down, "나⏎⏎가¦⏎"],
    ["the cursor at the start of the text", "가⏎⏎¦나⏎", up, "¦나⏎⏎가⏎"],
    ["a selection goes along", "가 ¦나¦ 다⏎⏎라", down, "라⏎⏎가 ¦나¦ 다"],
    ["a table between two texts needs blank lines on both sides", `${TABLE}| ¦1 |⏎# 제목⏎끝⏎`, down, ""],
    ["the first of the note", "¦가⏎⏎나", up, "still"],
    ["the last of the note", "가⏎⏎¦나⏎", down, "still"],
    ["the first below the front matter", "---⏎title: 가⏎---⏎본¦문⏎", up, "still"],
    ["a narrower number", "9. 가⏎10. ¦나⏎    - 안⏎      글⏎", up, "9. ¦나⏎   - 안⏎     글⏎10. 가⏎"],
    ["numbers that do not count", "1. 가⏎1. ¦나⏎1. 다", up, "1. ¦나⏎1. 가⏎1. 다"],
    ["a loose item keeps its second paragraph", "- ¦가⏎⏎  둘째⏎⏎- 나⏎", down, "- 나⏎⏎- ¦가⏎⏎  둘째⏎"],
    ["from its second paragraph", "- 가⏎⏎  둘¦째⏎⏎- 나⏎", down, "- 나⏎⏎- 가⏎⏎  둘¦째⏎"],
    ["tabs and blanks in one list", "- 가⏎⇥- ¦나⏎    - 다⏎- 라⏎", down, "- 가⏎    - 다⏎⇥- ¦나⏎- 라⏎"],
    ["an item without a text to the top, below a blank line", "- 가⏎⏎  - 나⏎  - ¦⏎", up, "- 가⏎⏎  - ¦⏎  - 나⏎"],
    ["a task keeps its box", "- [ ] 하나⏎- [x] ¦둘⏎", up, "- [x] ¦둘⏎- [ ] 하나⏎"],
    [
      "from the code in an item",
      "- 가⏎  ```⏎  코¦드⏎    둘⏎  ```⏎- 나⏎",
      down,
      "- 나⏎- 가⏎  ```⏎  코¦드⏎    둘⏎  ```⏎",
    ],
    [
      "code under a number that gets wider",
      "9. ¦가⏎   ```⏎   코드⏎⇥둘⏎   ```⏎10. 나⏎",
      down,
      "9. 나⏎10. ¦가⏎    ```⏎    코드⏎     둘⏎    ```⏎",
    ],
    ["the numbers of a list that is indented", "  1. ¦가⏎  2. 나⏎", down, "  1. 나⏎  2. ¦가⏎"],
    ["and of one behind blanks and a tab", "- 가⏎  ⇥1. ¦나⏎  ⇥2. 다⏎", down, "- 가⏎  ⇥1. 다⏎  ⇥2. ¦나⏎"],
    ["a list in a quote goes with it", "> - 가⏎> - ¦나⏎⏎끝⏎", down, "끝⏎⏎> - 가⏎> - ¦나⏎"],
    ["a quote in an item too", "- 가⏎  > - ¦안⏎- 나⏎", down, "- 나⏎- 가⏎  > - ¦안⏎"],
    ["a list in Markdown code is code", "```md⏎- 가⏎- ¦나⏎```⏎⏎끝⏎", down, "끝⏎⏎```md⏎- 가⏎- ¦나⏎```⏎"],
    ["over a database", "앞¦⏎⏎```devbox-db⏎id: a⏎```⏎⏎뒤⏎", down, "```devbox-db⏎id: a⏎```⏎⏎앞¦⏎⏎뒤⏎"],
    [
      "raw HTML goes block by block",
      "<details>⏎<b>¦요약</b>⏎⏎안⏎⏎</details>⏎",
      down,
      "안⏎⏎<details>⏎<b>¦요약</b>⏎⏎</details>⏎",
    ],
    ["two lists that meet are joined", "- 가⏎⏎# 제¦목⏎⏎- 나⏎", down, "- 가⏎⏎- 나⏎⏎# 제¦목⏎"],
  ])("%s", (_, marked, command, want) => {
    expect(run(marked, command)).toBe(want || `# 제목⏎⏎${TABLE}| ¦1 |⏎⏎끝⏎`);
  });

  test.each<[string, string, Command, string]>([
    ["down over two", "¦하나⏎⏎둘⏎⏎⏎셋⏎⏎넷⏎", to("넷"), "둘⏎⏎⏎셋⏎⏎¦하나⏎⏎넷⏎"],
    ["up over two", "하나⏎⏎둘⏎⏎셋⏎⏎넷¦⏎", to("하나"), "넷¦⏎⏎하나⏎⏎둘⏎⏎셋⏎"],
    ["to the end", "하¦나⏎⏎둘⏎⏎셋⏎", to(), "둘⏎⏎셋⏎⏎하¦나⏎"],
    ["to the end without a line break there", "하¦나⏎⏎둘⏎⏎셋", to(), "둘⏎⏎셋⏎⏎하¦나"],
    ["a text to one that has no blank line above", "¦가⏎⏎나⏎# 제목⏎다⏎", to("다"), "나⏎# 제목⏎⏎¦가⏎⏎다⏎"],
    [
      "a table between two texts",
      `${TABLE}| ¦1 |⏎⏎가⏎⏎나⏎# 제목⏎다⏎`,
      to("# 제목"),
      `가⏎⏎나⏎${TABLE}| ¦1 |⏎# 제목⏎다⏎`,
    ],
    ["a table under a quote", `¦${TABLE}⏎가⏎⏎> 나⏎# 제목⏎`, to("# 제목"), `가⏎⏎> 나⏎⏎¦${TABLE}⏎# 제목⏎`],
    ["the text it leaves does not join", "가⏎# ¦제목⏎나⏎⏎다⏎⏎라⏎", to("라"), "가⏎⏎나⏎⏎다⏎⏎# ¦제목⏎⏎라⏎"],
    ["items with children, up", "- 가⏎  - 안⏎- 나⏎- ¦다⏎  - 속⏎", to("가"), "- ¦다⏎  - 속⏎- 가⏎  - 안⏎- 나⏎"],
    ["items to the end", "- ¦가⏎- 나⏎- 다", to(), "- 나⏎- 다⏎- ¦가"],
    ["numbers of another width", "9. 가⏎10. 나⏎11. ¦다⏎    - 안⏎", to("가"), "9. ¦다⏎   - 안⏎10. 가⏎11. 나⏎"],
    ["one place down", "¦하나⏎⏎둘⏎⏎셋⏎", to("셋"), "둘⏎⏎¦하나⏎⏎셋⏎"],
    ["it is there already", "¦하나⏎⏎둘⏎⏎셋⏎", to("둘"), "still"],
    ["before itself", "¦하나⏎⏎둘⏎⏎셋⏎", to("하나"), "still"],
    ["the last to the end", "하나⏎⏎둘⏎⏎¦셋⏎", to(), "still"],
    ["not out of its list", "- ¦가⏎- 나⏎⏎글⏎", to("글"), "still"],
    ["not into a list", "- 가⏎- 나⏎⏎¦글⏎", to("나"), "still"],
    ["not over the front matter", "---⏎title: 가⏎---⏎하나⏎⏎¦둘⏎", to("title"), "still"],
  ])("far: %s", (_, marked, command, want) => {
    expect(run(marked, command)).toBe(want);
  });
});

describe("copying", () => {
  test.each<[string, string, string]>([
    ["a paragraph with a blank line between", "가¦⏎⏎나⏎", "가⏎⏎¦가⏎⏎나⏎"],
    ["a heading right above text", "# 제¦목⏎본문⏎", "# 제목⏎⏎# ¦제목⏎본문⏎"],
    ["an item as close as its neighbours", "- 가¦⏎  - 안⏎- 나⏎", "- 가⏎  - 안⏎- ¦가⏎  - 안⏎- 나⏎"],
    ["a loose item", "- 가⏎⏎- 나¦⏎", "- 가⏎⏎- 나⏎⏎- ¦나⏎"],
    ["the only item", "- [x] 가¦", "- [x] 가⏎- [x] ¦가"],
    ["the numbers behind go up by one", "1. 가¦⏎2. 나⏎3. 다", "1. 가⏎2. ¦가⏎3. 나⏎4. 다"],
    ["and push what is under them", "8. 가¦⏎9. 나⏎   - 안⏎", "8. 가⏎9. ¦가⏎10. 나⏎    - 안⏎"],
    ["numbers that do not count", "1. 가¦⏎1. 나⏎", "1. 가⏎1. ¦가⏎1. 나⏎"],
    ["in a list that is indented", "  1. 가¦⏎  2. 나⏎", "  1. 가⏎  2. ¦가⏎  3. 나⏎"],
    ["the last block without a line break", "가⏎⏎나¦", "가⏎⏎나⏎⏎¦나"],
    ["a footnote", "[^1]: 가¦⏎⏎    둘째⏎⏎끝", "[^1]: 가⏎⏎    둘째⏎⏎¦[^1]: 가⏎⏎    둘째⏎⏎끝"],
    ["code that would become one block", "    코¦드⏎", "differs"],
    ["a database", "```devbox-db⏎i¦d: a⏎```⏎", "database"],
    [
      "the code of a database in an item",
      "- 가¦⏎⏎  ```devbox-db⏎  a⏎  ```⏎",
      "- 가⏎⏎  ```devbox-db⏎  a⏎  ```⏎- ¦가⏎⏎  ```devbox-db⏎  a⏎  ```⏎",
    ],
  ])("%s", (_, marked, want) => {
    expect(run(marked, duplicate)).toBe(want);
  });
});

describe("deleting", () => {
  test.each<[string, string, string]>([
    ["a paragraph", "가⏎⏎나¦⏎⏎다", "가⏎⏎¦다"],
    ["a heading between two texts", "가⏎# 제목¦⏎나", "가⏎⏎¦나"],
    ["a heading between two lists", "- 가⏎⏎# 제목¦⏎⏎- 나⏎", "- 가⏎⏎- ¦나⏎"],
    ["the numbers behind go down by one", "1. 가¦⏎2. 나⏎3. 다", "1. ¦나⏎2. 다"],
    ["the only block", "가¦⏎", "¦⏎"],
    ["the last block", "가⏎⏎나¦⏎", "가¦⏎"],
    ["an item with its children", "- 가¦⏎  - 안⏎- 나⏎", "- ¦나⏎"],
    ["the last item", "- 가⏎- 나¦⏎⏎글⏎", "- 가¦⏎⏎글⏎"],
    ["the only item of a nested list leaves no blank line", "- 가⏎  - 안¦⏎- 나⏎", "- 가¦⏎- 나⏎"],
    ["the only item between two texts", "가⏎⏎- 나¦⏎⏎다⏎", "가⏎⏎¦다⏎"],
    ["the only item right between two texts", "가⏎- 나¦⏎⏎다⏎", "가⏎⏎¦다⏎"],
    ["a narrower number", "9. 가¦⏎10. 나⏎    - 안⏎", "9. ¦나⏎   - 안⏎"],
    ["numbers that do not count", "1. 가⏎1. 나¦⏎1. 다⏎", "1. 가⏎1. ¦다⏎"],
    ["below the front matter", "---⏎title: 가⏎---⏎본문¦⏎⏎끝⏎", "---⏎title: 가⏎---⏎¦끝⏎"],
    ["all below the front matter", "---⏎title: 가⏎---⏎본문¦⏎", "---⏎title: 가⏎---⏎¦⏎"],
    ["a database", "```devbox-db⏎i¦d: a⏎```⏎⏎글⏎", "¦글⏎"],
    [
      "code with blanks on a line of its own, under a number that gets narrower",
      `1. ¦가⏎${[2, 3, 4, 5, 6, 7, 8, 9].map((n) => `${n}. 글⏎`).join("")}10. 나⏎    \`\`\`⏎    a⏎      ⏎    \`\`\`⏎`,
      `1. ¦글⏎${[2, 3, 4, 5, 6, 7, 8].map((n) => `${n}. 글⏎`).join("")}9. 나⏎   \`\`\`⏎   a⏎     ⏎   \`\`\`⏎`,
    ],
  ])("%s", (_, marked, want) => {
    expect(run(marked, remove)).toBe(want);
  });
});

describe("footnotes", () => {
  const NOTE = "글[^1] 끝⏎⏎[^1]: 설명⏎⏎    둘째 문단⏎⏎끝 문단";
  test("a block goes over the whole footnote", () => {
    expect(run(`¦${NOTE}`, down)).toBe("[^1]: 설명⏎⏎    둘째 문단⏎⏎¦글[^1] 끝⏎⏎끝 문단");
  });
  test("a footnote goes with its second paragraph", () => {
    const state = open(NOTE);
    expect(after(state, remove(state, blockIn(state, "설명")))).toBe("글[^1] 끝⏎⏎¦끝 문단");
    expect(after(state, remove(state, blockIn(state, "둘째 문단")))).toBe("글[^1] 끝⏎⏎¦끝 문단");
  });
  test("nothing lands inside one", () => {
    expect(run("¦글⏎# 제목⏎[^1]: 설명⏎", to())).toBe("# 제목⏎[^1]: 설명⏎⏎¦글⏎");
    expect(run("[^1]: 설명⏎⏎    둘째⏎# 제목⏎¦글⏎", up)).toBe("[^1]: 설명⏎⏎    둘째⏎⏎¦글⏎⏎# 제목⏎");
    expect(run("[^1]: 설명⏎⏎글⏎⏎    코¦드⏎", up)).toBe("differs");
  });
  test("one that begins right below text is a block of its own", () => {
    expect(run("글이다⏎[^1]: 설명의 ¦글⏎⏎끝⏎", down)).toBe("글이다⏎⏎끝⏎⏎[^1]: 설명의 ¦글⏎");
  });
});

describe("what is not done", () => {
  const front = "---⏎ti¦tle: 가⏎---⏎⏎본문⏎";
  const openFence = "앞⏎⏎```js⏎let ¦a;⏎";
  test.each<[string, string, Command, string]>([
    ["the front matter does not move", front, down, "front"],
    ["nor is it copied", front, duplicate, "front"],
    ["nor deleted", front, remove, "front"],
    ["code without an end does not move", openFence, up, "openFence"],
    ["nor is it copied", openFence, duplicate, "openFence"],
    ["nor deleted: it holds the rest of the note", openFence, remove, "openFence"],
    ["nothing goes into it", "앞¦⏎⏎```js⏎let a;⏎", down, "openFence"],
    ["not in an item either", "- 가¦⏎  ```⏎  코드⏎- 나⏎", down, "openFence"],
    ["a rule does not become front matter", "가⏎⏎--¦-⏎⏎나⏎⏎---⏎⏎다⏎", up, "frontMade"],
    ["nor when the block above it goes", "가¦⏎⏎---⏎⏎나⏎⏎---⏎⏎다⏎", remove, "frontMade"],
    ["an item on the line of its parent", "- - 가⏎  - ¦나⏎", up, "sameLine"],
    ["text that would go on in a list", "- 가⏎- 나¦⏎글⏎", up, "- 나¦⏎글⏎- 가⏎"],
    // To the daemon and to GitHub `- ` right below a text underlines it.
    ["an item without a text to the top of its list", "- 가⏎  - 나⏎  - ¦⏎", up, "differs"],
    ["or what stands above it", "- 가⏎  - ¦나⏎  - ⏎", remove, "differs"],
  ])("%s", (_, marked, command, want) => {
    expect(run(marked, command)).toBe(want);
  });

  test("a note that is not read in time is not taken for one without blocks", () => {
    // Without a language there is no tree, as when it does not come in time.
    const unread = EditorState.create({ doc: "가\n\n나\n" });
    expect(unitAt(unread, 0, 0)).toBe("unread");
    expect(unitAt(unread, 2, 0)).toBeNull();
    const state = open("가⏎⏎나⏎");
    const unit = blockIn(state);
    for (const command of [up, down, to(), duplicate, remove])
      expect(command(unread, unit), String(command)).toEqual({ refused: "unread" });
  });
});

/** What stands between the two is written anew by the daemon (`crates/notes/src/daily.rs`). */
const [START, END] = ["<!-- devbox:summary:pc -->", "<!-- /devbox:summary -->"];
const OTHER = START.replace("pc", "집");

describe("the part of a daily note that Devbox writes", () => {
  const DAY = `## pc⏎${START}⏎### 오늘 한 일⏎- 09:00 요약⏎${END}⏎⏎메모⏎`;
  const at = (text: string) => DAY.replace(text, `¦${text}`);
  test.each<[string, string, Command]>([
    ["a text from below it", at("메모"), up],
    ["the heading above it", at("## pc"), down],
    ["a text from afar", at("메모"), to("### 오늘")],
    ["a copy of what is in it", at("### 오늘"), duplicate],
    ["a text of the same words", `${START}⏎메모⏎${END}⏎¦메모⏎`, up],
    ["from one such part into the other", `${START}⏎하나⏎${END}⏎${START}⏎¦둘⏎${END}⏎`, to("하나")],
    // The daemon writes only the first one of a PC, so the text was safe in the second.
    ["from the second one of a PC into an empty first", `${START}⏎${END}⏎${START}⏎¦둘⏎${END}⏎`, to(END)],
  ])("%s does not get into it", (_, marked, command) => {
    expect(run(marked, command)).toBe("summary");
  });

  test.each<[string, string, Command]>([
    ["deleting its first line", at(START), remove],
    ["deleting its last line", at(END), remove],
    ["another first line", at(START), duplicate],
    ["its first line behind its last one", `¦${START}⏎${END}⏎`, down],
    ["its last line in front of its first one", at(END), to("## pc")],
    ["its last line behind another text", at(END), to()],
    ["the first line of another PC in it", `${START}⏎${END}⏎¦${OTHER}⏎가⏎${END}⏎`, up],
  ])("it is not taken apart: %s", (_, marked, command) => {
    expect(run(marked, command)).toBe("summary");
  });

  test.each<[string, string, Command, string]>([
    ["within it", `${START}⏎1. 가⏎2. ¦나⏎${END}⏎`, up, `${START}⏎1. ¦나⏎2. 가⏎${END}⏎`],
    ["within it, with new blank lines", `${START}⏎가⏎# ¦나⏎다⏎${END}⏎`, up, `${START}⏎⏎# ¦나⏎⏎가⏎⏎다⏎${END}⏎`],
    ["out of it", `${START}⏎가⏎⏎¦나⏎${END}⏎`, down, `${START}⏎가⏎⏎${END}⏎¦나⏎`],
    ["over all of it", `¦메모⏎⏎${START}⏎가⏎${END}⏎`, to(), `${START}⏎가⏎${END}⏎⏎¦메모⏎`],
    ["with all of it", `\`\`\`⏎${START}⏎¦가⏎${END}⏎\`\`\`⏎끝⏎`, down, `끝⏎\`\`\`⏎${START}⏎¦가⏎${END}⏎\`\`\`⏎`],
    [
      "with all of it, over that of another PC",
      `\`\`\`⏎${START}⏎¦가⏎${END}⏎\`\`\`⏎<div>⏎${OTHER}⏎나⏎${END}⏎</div>⏎`,
      down,
      `<div>⏎${OTHER}⏎나⏎${END}⏎</div>⏎⏎\`\`\`⏎${START}⏎¦가⏎${END}⏎\`\`\`⏎`,
    ],
    ["deleting something in it", `${START}⏎- 가⏎- ¦나⏎${END}⏎`, remove, `${START}⏎- 가¦⏎${END}⏎`],
    ["deleting all of it", `\`\`\`⏎${START}⏎¦가⏎${END}⏎\`\`\`⏎⏎끝⏎`, remove, "¦끝⏎"],
    ["a first line without a last one", `${START}⏎가⏎⏎¦나⏎`, up, `${START}⏎¦나⏎⏎가⏎`],
    ["one that is indented", ` ${START}⏎가⏎${END}⏎¦나⏎`, up, ` ${START}⏎가⏎⏎¦나⏎⏎${END}⏎`],
    // These two lines only tell that something has been written already. Nothing behind them is replaced.
    ["below an inserted text", "<!-- devbox:insert:a:b -->⏎가⏎⏎¦나⏎", up, "<!-- devbox:insert:a:b -->⏎¦나⏎⏎가⏎"],
    ["over the line itself", "<!-- devbox:api-response:a:b -->⏎¦가⏎", up, "¦가⏎<!-- devbox:api-response:a:b -->⏎"],
  ])("goes on as anywhere: %s", (_, marked, command, want) => {
    expect(run(marked, command)).toBe(want);
  });
});

describe("the block at a place", () => {
  const at = (marked: string) => {
    const state = open(marked);
    const unit = unitAt(state, state.selection.main.head);
    return unit && unit !== "unread" ? [unit.kind, inLine(state.sliceDoc(unit.from, unit.to))] : unit;
  };
  test.each<[string, string[] | null]>([
    ["¦가⏎나", ["Paragraph", "가⏎나"]],
    ["가⏎¦⏎나", null],
    ["가⏎  ¦⏎나", null],
    ["  - 가¦⏎    글", ["ListItem", "  - 가⏎    글"]],
    ["- 가⏎  - ¦나⏎- 다", ["ListItem", "  - 나"]],
    ["- 가⏎  - 나⏎게으른¦ 줄⏎- 다", ["ListItem", "  - 나⏎게으른 줄"]],
    ["- - ¦가⏎  - 나", ["ListItem", "- - 가⏎  - 나"]],
    ["- ¦", ["ListItem", "- "]],
    ["> - 가⏎> - ¦나", ["Blockquote", "> - 가⏎> - 나"]],
    ["    ¦코드⏎⏎    둘", ["CodeBlock", "    코드⏎⏎    둘"]],
    ["---⏎a: 1⏎-¦--⏎글", ["front", "---⏎a: 1⏎---"]],
    ["---⏎a: 1⏎---¦", ["front", "---⏎a: 1⏎---"]],
    ["---⏎a: 1⏎---⏎¦글", ["Paragraph", "글"]],
    ["---⏎a: 1⏎¦글", ["Paragraph", "a: 1⏎글"]],
    ["¦", null],
  ])("%s", (marked, want) => {
    expect(at(marked)).toEqual(want);
  });

  test("the front matter has no node and is nobody's sibling", () => {
    const state = open(lines("---⏎a: 1⏎---⏎글⏎⏎- 가⏎- 나"));
    expect(unitAt(state, 0)).toEqual({ kind: "front", from: 0, to: 12, item: false, node: null });
    const texts = (needle: string) =>
      siblings(state, blockIn(state, needle)).map(({ from, to }) => inLine(state.sliceDoc(from, to)));
    expect(texts("글")).toEqual(["글", "- 가⏎- 나"]);
    expect(texts("나")).toEqual(["- 가", "- 나"]);
  });
});
