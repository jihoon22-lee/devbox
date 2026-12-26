import { describe, expect, test } from "vitest";
import { level } from "./level";
import { after, blockIn, open } from "./test-notes";

const run = (marked: string, dir: 1 | -1) => {
  const state = open(marked);
  return after(state, level(state, blockIn(state), dir));
};

describe("deeper", () => {
  test.each([
    ["with what is under it", "- 가⏎- ¦나⏎  - 안⏎- 다⏎", "- 가⏎  - ¦나⏎    - 안⏎- 다⏎"],
    ["behind the blanks of the last child", "- 가⏎⇥- 하나⏎- 나¦⏎", "- 가⏎⇥- 하나⏎⇥- 나¦⏎"],
    ["behind blanks and a tab", "- 가⏎  ⇥- 안⏎- 나¦⏎", "- 가⏎  ⇥- 안⏎  ⇥- 나¦⏎"],
    ["in a list that is indented", "  1. 가⏎  2. ¦나⏎  3. 다⏎", "  1. 가⏎     1. ¦나⏎  2. 다⏎"],
    ["an item that Enter has just made", "- 가⏎- ¦⏎", "- 가⏎  - ¦⏎"],
    ["and one with a number", "1. 가⏎2. ¦⏎", "1. 가⏎   1. ¦⏎"],
    ["and one over others", "- 가⏎- ¦⏎  - 나⏎", "- 가⏎  - ¦⏎    - 나⏎"],
    ["with the next number", "1. 가⏎   1. 하나⏎2. 나¦⏎3. 다⏎", "1. 가⏎   1. 하나⏎   2. 나¦⏎2. 다⏎"],
    ["under a wide number", "10. 가⏎11. 나¦⏎", "10. 가⏎    1. 나¦⏎"],
    ["numbers that do not count stay", "1. 가⏎1. 나¦⏎1. 다⏎", "1. 가⏎   1. 나¦⏎1. 다⏎"],
    ["a bullet goes on a list with numbers", "- 가⏎  1. 하나⏎- ¦나⏎", "- 가⏎  1. 하나⏎  2. ¦나⏎"],
    ["a number goes on a list with bullets", "1. 가⏎   * 하나⏎2. ¦나⏎", "1. 가⏎   * 하나⏎   * ¦나⏎"],
    [
      "behind a text under the list it is one of its own",
      "1. 가⏎   - 안⏎⏎   글⏎2. 나¦⏎",
      "1. 가⏎   - 안⏎⏎   글⏎   1. 나¦⏎",
    ],
    ["a task", "- [ ] 가⏎- [x] 나¦⏎", "- [ ] 가⏎  - [x] 나¦⏎"],
    ["a second paragraph", "- 가⏎- 나⏎⏎  둘¦째⏎- 다⏎", "- 가⏎  - 나⏎⏎    둘¦째⏎- 다⏎"],
    ["a line that is not indented", "- 가⏎- 나⏎게으¦른⏎", "- 가⏎  - 나⏎  게으¦른⏎"],
    ["code", "- 가⏎- ¦나⏎  ```js⏎  a⏎⇥b⏎⏎    c⏎  ```⏎", "- 가⏎  - ¦나⏎    ```js⏎    a⏎      b⏎⏎      c⏎    ```⏎"],
    [
      "code with blanks on a line of its own",
      "- 가⏎- ¦나⏎  ```⏎  a⏎      ⏎  b⏎  ```⏎",
      "- 가⏎  - ¦나⏎    ```⏎    a⏎        ⏎    b⏎    ```⏎",
    ],
    [
      "blanks in code that are no part of it stay",
      "- 가⏎- ¦나⏎  ```⏎  a⏎  ⏎  b⏎  ```⏎",
      "- 가⏎  - ¦나⏎    ```⏎    a⏎  ⏎    b⏎    ```⏎",
    ],
    [
      "in the part of a daily note that Devbox writes",
      "<!-- devbox:summary:pc -->⏎- 가⏎- ¦나⏎<!-- /devbox:summary -->⏎",
      "<!-- devbox:summary:pc -->⏎- 가⏎  - ¦나⏎<!-- /devbox:summary -->⏎",
    ],
    ["tabs and blanks in one list", "- 가⏎  - 안⏎- ¦나⏎⇥- 다⏎    - 라⏎", "- 가⏎  - 안⏎  - ¦나⏎      - 다⏎      - 라⏎"],
    ["what hangs under a number that gets narrower", "9. 가⏎10. ¦나⏎    - 안⏎", "9. 가⏎   1. ¦나⏎      - 안⏎"],
    ["under an item on the line of another one", "- - 가⏎  - ¦나⏎", "- - 가⏎    - ¦나⏎"],
    ["the first item has nothing to go under", "- ¦가⏎- 나⏎", "still"],
    ["nor has the first one of a nested list", "- 가⏎  - ¦나⏎", "still"],
    // The editor's grammar ends the list under an item without a text at a blank line.
    ["one that stands where it would go", "- ⏎  - 가⏎⏎  - ¦나⏎", "still"],
    ["text", "- 가⏎⏎¦글⏎", "still"],
    ["the front matter", "---⏎ta¦gs:⏎- a⏎---⏎", "front"],
    ["code without an end", "- 가⏎- ¦나⏎  ```⏎  a⏎", "openFence"],
  ])("%s", (_, marked, want) => {
    expect(run(marked, 1)).toBe(want);
  });
});

describe("back", () => {
  test.each([
    ["what stood behind it comes under it", "- 가⏎  - ¦나⏎  - 다⏎- 라⏎", "- 가⏎- ¦나⏎  - 다⏎- 라⏎"],
    [
      "with the number behind that of the item it was in",
      "1. 가⏎   1. ¦나⏎   2. 다⏎2. 라⏎",
      "1. 가⏎2. ¦나⏎   1. 다⏎3. 라⏎",
    ],
    ["with the bullet of the item it was in", "- 가⏎  1. ¦안⏎  2. 속⏎- 다⏎", "- 가⏎- ¦안⏎  1. 속⏎- 다⏎"],
    ["with what is under it", "- 가⏎  - ¦나⏎    - 안⏎- 다⏎", "- 가⏎- ¦나⏎  - 안⏎- 다⏎"],
    ["those behind go on with its own numbers", "- 가⏎  1. ¦나⏎     1. 안⏎  2. 다⏎", "- 가⏎- ¦나⏎  1. 안⏎  2. 다⏎"],
    ["those behind go as far as its text", "9. 가⏎   - ¦나⏎   - 다⏎", "9. 가⏎10. ¦나⏎    - 다⏎"],
    // To the daemon and to GitHub the last line would underline the one above it.
    ["over one without a text", "- 가⏎  - ¦나⏎  - ⏎", "differs"],
    ["one without a text", "- 가⏎  - 나⏎    - ¦⏎", "- 가⏎  - 나⏎  - ¦⏎"],
    ["with tabs", "- 가⏎⇥- ¦나⏎⇥⇥- 안⏎⇥- 다⏎", "- 가⏎- ¦나⏎⇥- 안⏎⇥- 다⏎"],
    ["one level at a time", "- 가⏎  - 나⏎    1. ¦하나⏎    2. 둘⏎", "- 가⏎  - 나⏎  - ¦하나⏎    1. 둘⏎"],
    ["numbers that do not count stay", "1. 가⏎   - ¦나⏎1. 다⏎", "1. 가⏎1. ¦나⏎1. 다⏎"],
    ["in a list that is indented", "  - 가⏎    - ¦나⏎", "  - 가⏎  - ¦나⏎"],
    ["an item at the top", "- 가⏎- ¦나⏎", "still"],
    [
      "with code that has blanks on a line of its own",
      "- 가⏎  - ¦나⏎    ```⏎    a⏎        ⏎    b⏎    ```⏎",
      "- 가⏎- ¦나⏎  ```⏎  a⏎      ⏎  b⏎  ```⏎",
    ],
    // As many blanks as before would be more than the code begins behind.
    [
      "with as many of them as the code is indented",
      "- 가⏎  - ¦나⏎    ```⏎    a⏎    ⏎    b⏎    ```⏎",
      "- 가⏎- ¦나⏎  ```⏎  a⏎  ⏎  b⏎  ```⏎",
    ],
    ["with code", "- 가⏎  - ¦나⏎    ```⏎    a⏎      b⏎    ```⏎", "- 가⏎- ¦나⏎  ```⏎  a⏎    b⏎  ```⏎"],
  ])("%s", (_, marked, want) => {
    expect(run(marked, -1)).toBe(want);
  });

  test("and deeper again it is where it was", () => {
    const note = "- 가⏎  - 나¦⏎    - 안⏎- 다⏎";
    expect(run(run(note, -1), 1)).toBe(note);
  });
});
