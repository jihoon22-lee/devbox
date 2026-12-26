/** The hidden Markdown marks of the edit view: what is typed, pressed and clicked beside them. */
import { call, type EditorPage, expect, test } from "./editor-page";

const inLine = (text: string) => text.replaceAll("\n", "⏎");
const lines = (text: string) => text.replaceAll("⏎", "\n");
async function press({ page }: EditorPage, keys: string) {
  for (const key of keys.split(" ").filter(Boolean)) await page.keyboard.press(key);
}
const frames = ({ page }: EditorPage) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
/** The text with its cursor, in one line. */
const marked = async (editor: EditorPage) => inLine(await call(editor, "marked"));
/** The line the cursor is on. */
const line = async (editor: EditorPage) =>
  (await call(editor, "marked")).split("\n").find((text) => text.includes("¦"));

/** The note with its cursor, what is typed and the note then. */
const PLACES: Record<string, [string, string, string]> = {
  "the end of a paragraph": ["가나다 ¦", "한글 입력", "가나다 한글 입력"],
  "inside bold": ["앞 **굵¦은** 뒤", "하나의", "앞 **굵하나의은** 뒤"],
  "in front of bold": ["앞 ¦**굵은** 뒤", "한글", "앞 한글**굵은** 뒤"],
  "behind bold": ["앞 **굵은**¦ 뒤", "한글", "앞 **굵은**한글 뒤"],
  "a blank in front of bold": ["앞¦ **굵은** 뒤", "한글", "앞한글 **굵은** 뒤"],
  "the start of a heading": ["# ¦제목\n본문", "한글", "# 한글제목\n본문"],
  "the end of a heading": ["# 제목¦\n본문", "이다", "# 제목이다\n본문"],
  "in front of a heading's mark": ["¦# 제목\n본문", "글", "글# 제목\n본문"],
  "the start of an item": ["- ¦항목\n- 둘", "한글", "- 한글항목\n- 둘"],
  "the end of an item": ["- 항목¦\n- 둘", "한글", "- 항목한글\n- 둘"],
  "a task": ["- [ ] ¦할 일", "한글", "- [ ] 한글할 일"],
  "the start of a quote": ["> ¦인용문", "한글", "> 한글인용문"],
  "the end of a quote": ["> 인용문¦", "한글", "> 인용문한글"],
  "the title of a callout": ["> [!NOTE] ¦제목\n> 글", "한글", "> [!NOTE] 한글제목\n> 글"],
  "the start of a line": ["첫 줄\n¦둘째 줄", "하나의 ", "첫 줄\n하나의 둘째 줄"],
  "an empty line between blocks": ["# 제목\n\n¦\n\n- 목록", "한글 입력", "# 제목\n\n한글 입력\n\n- 목록"],
  "an empty note": ["¦", "하나", "하나"],
  "the text of a link": ["[링¦크](https://example.com/a)", "한글", "[링한글크](https://example.com/a)"],
  "behind a link": ["[링크](https://example.com/a)¦", "한글", "[링크](https://example.com/a)한글"],
  "inside code": ["`코¦드` 뒤", "한글", "`코한글드` 뒤"],
  "a new heading": ["¦", "# 한글 제목", "# 한글 제목"],
  "a new item": ["¦", "- 하나의 일", "- 하나의 일"],
  "new bold text": ["말 ¦ 끝", "**굵은 글**", "말 **굵은 글** 끝"],
  "a slash": ["¦", "/표", "/표"],
  "over selected bold text": ["앞 ¦**굵은**¦ 뒤", "한글", "앞 한글 뒤"],
  "the start of a nested item": ["- 가\n  - ¦나\n  - 다", "한글", "- 가\n  - 한글나\n  - 다"],
  "the end of a nested item": ["- 가\n  - 나¦\n  - 다", "한글", "- 가\n  - 나한글\n  - 다"],
  "a third level with tabs": ["- 가\n\t- 나\n\t\t- ¦다\n", "한글", "- 가\n\t- 나\n\t\t- 한글다\n"],
  "the start of a numbered item": ["9. 가\n10. ¦나", "한글", "9. 가\n10. 한글나"],
  "the end of a numbered item": ["9. 가¦\n10. 나", "한글", "9. 가한글\n10. 나"],
  "an empty numbered item": ["1. 가\n2. ¦\n\n끝", "한글", "1. 가\n2. 한글\n\n끝"],
  "an empty item": ["- 가\n- ¦\n\n끝", "한글", "- 가\n- 한글\n\n끝"],
  "an empty nested task": ["- 가\n  - [ ] ¦\n\n끝", "한글", "- 가\n  - [ ] 한글\n\n끝"],
  "the second line of an item": ["- 첫 줄\n  ¦둘째 줄", "한글", "- 첫 줄\n  한글둘째 줄"],
  "the second paragraph of an item": ["- 첫 줄\n\n  둘째¦ 문단\n- 끝", "한글", "- 첫 줄\n\n  둘째한글 문단\n- 끝"],
  "a list in a quote": ["> - 가\n>   - ¦나", "한글", "> - 가\n>   - 한글나"],
  "right in front of a nested mark": ["- 가\n  ¦- 나", "글", "- 가\n  글- 나"],
  "wide blanks behind a mark, 1": ["-¦   글", "한글", "-한글   글"],
  "wide blanks behind a mark, 2": ["- ¦  글", "한글", "- 한글  글"],
  "wide blanks behind a mark, 3": ["-  ¦ 글", "한글", "-  한글 글"],
  "wide blanks behind a mark, 4": ["-   ¦글", "한글", "-   한글글"],
};

for (const zoom of [1, 1.5]) {
  test(`a word is composed as in a plain field at every place, ${zoom * 100}%`, async ({ editor }) => {
    test.slow();
    await editor.open("", { zoom });
    const plain = new Map<string, { starts: number; ends: number }>();
    for (const [name, [note, typed, want]] of Object.entries(PLACES)) {
      if (!plain.has(typed)) {
        await call(editor, "plainField", "¦");
        await editor.ime.type(typed);
        const { starts, ends } = await editor.read();
        plain.set(typed, { starts, ends });
        await call(editor, "plainField", null);
      }
      await call(editor, "put", note);
      await editor.ime.type(typed);
      const { text, starts, ends } = await editor.read();
      expect.soft({ name, text, starts, ends }).toEqual({ name, text: want, ...plain.get(typed) });
    }
    expect((await editor.read()).failed).toBe(0);
  });
}

test("a word is composed in the item that Enter has just made", async ({ editor }) => {
  await editor.open("");
  await call(editor, "put", "- 첫째¦ 둘째");
  await press(editor, "Enter");
  await editor.ime.type("한글");
  expect(await marked(editor)).toBe("- 첫째⏎- 한글¦ 둘째");
});

const FRONT = "---\ntitle: 장애\n---\n";
const TABLE = "| a | b |\n|---|---|\n| 1 | 2 |\n\n본문\n";
/** Notes just opened, and where the first letters go: to X. */
const OPENED: [string, string][] = [
  ["# 제목\n본문", "# X제목\n본문"],
  ["- 항목\n- 둘", "- X항목\n- 둘"],
  ["> 인용\n", "> X인용\n"],
  ["1. 하나\n2. 둘", "1. X하나\n2. 둘"],
  ["- [ ] 할 일", "- [ ] X할 일"],
  ["> - [x] 일\n", "> - [x] X일\n"],
  ["> [!NOTE] 제목\n> 글", "> [!NOTE] X제목\n> 글"],
  ["> [!NOTE]\n> 글", "> [!NOTE] X\n> 글"],
  ["**굵은** 글", "X**굵은** 글"],
  ["[링크](https://e.com/a) 뒤", "X[링크](https://e.com/a) 뒤"],
  ["`코드` 뒤", "X`코드` 뒤"],
  ["\\*별\\*", "X\\*별\\*"],
  ["제목\n===\n", "X제목\n===\n"],
  ["", "X"],
  ["\n\n\n", "X\n\n\n"],
  [`${FRONT}## 제목\n`, `${FRONT}## X제목\n`],
  [`${FRONT}\n글\n`, `${FRONT}X\n글\n`],
  [FRONT, `${FRONT}X`],
  [FRONT.trimEnd(), `${FRONT}X`],
  // Text cannot go on in these: it becomes a paragraph in front of them.
  [TABLE, `X\n\n${TABLE}`],
  [FRONT + TABLE, `${FRONT}X\n\n${TABLE}`],
  ["```js\n1\n```\n", "X\n\n```js\n1\n```\n"],
  ["***\n글\n", "X\n\n***\n글\n"],
  ["<!-- a -->\n글\n", "X\n\n<!-- a -->\n글\n"],
  ["    코드\n", "X\n\n    코드\n"],
  ["![그림](a.png)\n\n본문\n", "X\n\n![그림](a.png)\n\n본문\n"],
  ["![그림](a.png) 뒤\n", "X![그림](a.png) 뒤\n"],
  ["[참조]: https://e.com\n", "X\n\n[참조]: https://e.com\n"],
];
for (const how of ["composed", "typed", "pasted"]) {
  test(`the first text of a note just opened goes to the text, ${how}`, async ({ editor }) => {
    test.slow();
    const { page, ime } = editor;
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
    await page.evaluate(() => navigator.clipboard.writeText("abc"));
    const text = how === "composed" ? "한글" : "abc";
    for (const [note, want] of OPENED) {
      await editor.open(note);
      await call(editor, "focus");
      if (how === "composed") await ime.type(text);
      else if (how === "typed") await page.keyboard.type(text);
      else await press(editor, "Control+v");
      const now = await editor.read();
      const composed = how === "composed" ? 2 : 0;
      expect
        .soft({ note, text: now.text, starts: now.starts, ends: now.ends })
        .toEqual({ note, text: want.replace("X", text), starts: composed, ends: composed });
      if (how !== "composed") expect.soft(await call(editor, "undoOnce")).toBe(note);
      expect.soft(await editor.undoAll()).toBe(note);
    }
    expect((await editor.read()).failed).toBe(0);
  });
}

test("a line copied whole goes below the front matter a note ends with", async ({ editor }) => {
  await editor.page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await editor.open("줄");
  await call(editor, "focus");
  await press(editor, "Control+c");
  await editor.open(FRONT.trimEnd());
  await call(editor, "focus");
  await press(editor, "Control+v");
  expect(await marked(editor)).toBe(inLine(`${FRONT}줄\n¦`));
  expect(await call(editor, "undoOnce")).toBe(FRONT.trimEnd());
});

test("a note just opened shows no mark until something is typed or pressed", async ({ editor }) => {
  // The properties are one line, which is none of the text.
  await editor.open(`${FRONT}# 큰 **제목**\n\n글`);
  expect((await editor.read()).shown).toBe("큰 제목\n\n글");
  await call(editor, "focus");
  expect((await editor.read()).shown).toBe("큰 제목\n\n글");
  await press(editor, "ArrowRight");
  expect((await editor.read()).shown).toBe("# 큰 제목\n\n글");
});

test("a note just opened shows its first mark before a key deletes from it", async ({ editor }) => {
  for (const key of ["Delete", "Control+Delete"]) {
    await editor.open("**굵은** 글");
    await call(editor, "focus");
    await press(editor, key);
    expect(await marked(editor)).toBe("¦**굵은** 글");
    expect((await editor.read()).shown).toBe("**굵은** 글");
  }
});

test("the first word of a note just made goes below its title", async ({ editor }) => {
  await editor.open("# 새 노트\n\n", { views: true, made: true });
  await call(editor, "focus");
  await editor.ime.type("한글");
  expect(await marked(editor)).toBe("# 새 노트⏎⏎한글¦");
});

const long =
  "아주 긴 글이라서 줄이 넘어가고 **다음 줄은** 글머리표가 아니라 글의 첫 글자 아래에서 `시작해야` 한다 그래야 보기 좋다 정말로 그렇다 [이름](https://e.com/a) 그래서 한 번 더 넘치게 길게 적는다 이쯤이면 **셋째 줄**";

/** How a line begins, with what Enter makes at its end, and above and below when it is pressed where its text begins. */
const HEADS: [head: string, next: string, above: string, below: string][] = [
  ["", "", "", ""],
  ["# ", "", "", "# "],
  ["- ", "- ", "- ", "- "],
  ["1. ", "2. ", "1. ", "2. "],
  ["- [ ] ", "- [ ] ", "- [ ] ", "- [ ] "],
  ["- [x] ", "- [ ] ", "- [ ] ", "- [x] "],
  ["> ", "> ", ">", "> "],
  ["> - ", "> - ", "> - ", "> - "],
  ["  - ", "  - ", "  - ", "  - "],
  ["> [!NOTE] ", "> ", "> ", "> [!NOTE] "],
];
const INLINE = {
  굵은: "**굵은**",
  기운: "*기운*",
  코드: "`코드`",
  지운: "~~지운~~",
  이름: "[이름](https://e.com/a)",
  겹친: "**[겹친](https://e.com/a)**",
};
for (const [head, next, above, below] of HEADS) {
  test(`marks at both ends of a line that begins with ${JSON.stringify(head)}`, async ({ editor }) => {
    test.slow();
    await editor.open("", {});
    const { page } = editor;
    const put = (text: string) => call(editor, "put", text);
    const whole = async () =>
      (await marked(editor)).replace(/^앞 글이 여기 있다⏎⏎/, "").replace(/⏎⏎뒤에 있는 글⏎$/, "");
    const clickAt = (x: number, y: number) => page.mouse.click(x, y).then(() => frames(editor));
    for (const [word, mark] of Object.entries(INLINE)) {
      const [first, last] = [`${head}${mark} 글`, `${head}글 ${mark}`];
      const go = async (text: string, keys: string) => {
        await put(`앞 글이 여기 있다¦\n\n${text}\n\n뒤에 있는 글\n`);
        await press(editor, `ArrowDown ArrowDown ${keys}`);
      };
      const from = async (note: string, key: string) => {
        await put(note);
        await press(editor, key);
        return line(editor);
      };
      const seen: Record<string, unknown> = {};
      const want: Record<string, unknown> = {};
      const check = (name: string, got: unknown, wanted: unknown) => {
        seen[name] = got;
        want[name] = wanted;
      };

      await go(last, "");
      check("down from a longer line", await line(editor), `${last}¦`);
      check("up from a longer line", await from(`${last}\n앞 글이 여기 있다¦`, "ArrowUp"), `${last}¦`);
      await go(last, "End");
      check("End", await line(editor), `${last}¦`);
      await page.keyboard.type("새");
      check("End, a letter", await line(editor), `${last}새¦`);
      await go(last, "End Enter");
      await page.keyboard.type("새");
      check("End, Enter, a letter", await whole(), `${last}⏎${next}새¦`);
      await go(last, "Home");
      check("Home", await line(editor), `${head}¦글 ${mark}`);
      await press(editor, "Shift+End Delete");
      check("Home, Shift+End, Delete", await whole(), `${head}¦`);
      await put(`앞¦\n\n${last}\n`);
      const { left, middle } = await call(editor, "letter", `앞\n\n${last}`.indexOf(word));
      await clickAt(left + 120, middle);
      check("a click behind the text", await line(editor), `${last}¦`);

      await go(first, "End Home");
      check("Home at a mark", await line(editor), `${head}¦${mark} 글`);
      await press(editor, "Enter");
      check("Home at a mark, Enter", await whole(), `${above}⏎${below}¦${mark} 글`);
      await go(first, "End Home Shift+End Delete");
      check("Home at a mark, Shift+End, Delete", await whole(), `${head}¦`);
      check("down in the first column", await from(`앞\n¦\n${first}`, "ArrowDown"), `${head}¦${mark} 글`);
      check("up in the first column", await from(`앞\n\n${first}\n¦`, "ArrowUp"), `${head}¦${mark} 글`);
      await put(`앞¦\n\n${first}\n`);
      const start = await call(editor, "letter", `앞\n\n${first}`.indexOf(word));
      // The block grip ends two pixels before unindented text once the hover is painted.
      await clickAt(start.left - 1, start.middle);
      check("a click in front of the text", await line(editor), `${head}¦${mark} 글`);
      expect.soft(seen, mark).toEqual(want);
    }
    expect((await editor.read()).failed).toBe(0);
  });
}

test("a page up or down lands where the text of a line begins or ends", async ({ editor }) => {
  await editor.open("");
  const rows = Array.from({ length: 90 }, (_, row) => `- **굵은** 글 ${row + 10} **끝**`);
  const places: [start: string, there: RegExp][] = [
    [`¦${rows[0]}`, /^- ¦\*\*굵은\*\* 글 (\d\d) \*\*끝\*\*$/],
    [`${rows[0]}¦`, /^- \*\*굵은\*\* 글 (\d\d) \*\*끝\*\*¦$/],
  ];
  for (const [start, there] of places) {
    await call(editor, "put", [start, ...rows.slice(1)].join("\n"));
    const row = async (key: string) => {
      await press(editor, key);
      return Number(there.exec((await line(editor)) ?? "")?.[1]);
    };
    const [first, second, back] = [await row("PageDown"), await row("PageDown"), await row("PageUp")];
    expect(first).toBeGreaterThan(15);
    expect(second).toBeGreaterThan(first);
    expect(back).toBeLessThan(second);
    expect(back).toBeGreaterThan(10);
  }
  // Whole lines, from the start of one to that of another.
  await call(editor, "put", `¦${rows.join("\n")}`);
  await press(editor, "Shift+PageDown");
  expect(await call(editor, "marked")).toMatch(/^¦- [^¦]+\n¦- [^¦]+$/);
});

/** What keys do where the text of a line begins or the line before it ends. */
const KEYS: [from: string, keys: string, to: string][] = [
  ["## 제목 글¦", "Home Enter", "⏎## ¦제목 글"],
  ["앞⏎## 제목¦", "Home Enter", "앞⏎⏎## ¦제목"],
  ["## 제¦목", "Enter", "## 제⏎¦목"],
  ["## 제목¦", "Enter", "## 제목⏎¦"],
  ["- [x] 끝낸 일¦", "Home Enter", "- [ ] ⏎- [x] ¦끝낸 일"],
  ["- [ ] 할 일¦", "Home Enter", "- [ ] ⏎- [ ] ¦할 일"],
  ["- 가⏎- 나¦⏎- 다", "Home Enter", "- 가⏎- ⏎- ¦나⏎- 다"],
  ["1. 가⏎2. 나¦⏎3. 다", "Home Enter", "1. 가⏎2. ⏎3. ¦나⏎4. 다"],
  ["1. [x] 가¦⏎2. [ ] 나", "Home Enter", "1. [ ] ⏎2. [x] ¦가⏎3. [ ] 나"],
  ["- ## 제목¦", "Home Enter", "- ⏎- ## ¦제목"],
  ["> 가¦", "Home Enter", ">⏎> ¦가"],
  ["> ## 가¦", "Home Enter", "> ⏎> ## ¦가"],
  ["> [!NOTE] 글¦", "Home Enter", "> ⏎> [!NOTE] ¦글"],
  ["> - [x] 가¦", "Home Enter", "> - [ ] ⏎> - [x] ¦가"],
  ["- 위⏎  - [x] 안¦⏎  - 속", "Home Enter", "- 위⏎  - [ ] ⏎  - [x] ¦안⏎  - 속"],
  ["- **굵은** 글¦", "Home Enter", "- ⏎- ¦**굵은** 글"],
  ["**굵은** 글¦", "Home Enter", "⏎¦**굵은** 글"],
  ["## 제목¦", "Home Backspace", "¦제목"],
  ["- [x] 일¦", "Home Backspace", "- ¦일"],
  ["- [ ] 일¦", "Home Backspace Backspace", "¦일"],
  ["1. [ ] 일¦", "Home Backspace", "1. ¦일"],
  ["> 글¦", "Home Backspace", "¦글"],
  ["- 가⏎- 나¦", "Home Backspace", "- 가⏎  ¦나"],
  ["> ### 글¦", "Home Backspace", "> ¦글"],
  ["> [!NOTE] 글¦", "Home Backspace", "> ¦글"],
  ["- ## 글¦", "Home Backspace", "- ¦글"],
  ["앞⏎**굵은** 글¦", "Home Backspace", "앞¦**굵은** 글"],
  ["글¦⏎## 제목", "Delete", "글¦제목"],
  ["글¦⏎- [x] 일", "Delete", "글¦일"],
  ["- 가¦⏎- 나", "Delete", "- 가¦나"],
  ["- 가¦⏎  - 나", "Delete", "- 가¦나"],
  ["> 가¦⏎> 나", "Delete", "> 가¦나"],
  ["글¦⏎⏎## 제목", "Delete", "글¦⏎## 제목"],
  ["¦⏎## 제목", "Delete", "¦## 제목"],
  ["글¦⏎**굵은** 글", "Delete", "글¦**굵은** 글"],
  ["- 가⏎  이어진¦⏎  줄", "Delete", "- 가⏎  이어진¦줄"],
  ["1. 가¦⏎2. 나⏎3. 다", "Delete", "1. 가¦나⏎3. 다"],
  // The other keys that delete: what Backspace and Delete do where text begins or ends, else up to a hidden mark.
  ["- [x] ¦끝낸 일", "Control+Backspace", "- ¦끝낸 일"],
  ["- [x] ¦끝낸 일", "Shift+Backspace", "- ¦끝낸 일"],
  ["## ¦제목", "Control+Backspace", "¦제목"],
  ["- 가⏎- ¦나", "Control+Backspace", "- 가⏎  ¦나"],
  ["- 가⏎- ¦나", "Shift+Backspace", "- 가⏎  ¦나"],
  ["> ¦글", "Control+Backspace", "¦글"],
  ["- 가⏎¦나", "Control+Backspace", "- 가¦나"],
  ["앞 **굵은 글** ¦뒤", "Control+Backspace", "앞 **굵은 글**¦뒤"],
  ["앞 [이름](https://e.com/a) ¦뒤", "Control+Backspace", "앞 [이름](https://e.com/a)¦뒤"],
  ["앞 `코드`.¦ 뒤", "Control+Backspace", "앞 `코드`¦ 뒤"],
  ["앞 가나¦ 뒤", "Control+Backspace", "앞 ¦ 뒤"],
  ["앞¦ **굵은 글** 뒤", "Control+Delete", "앞¦**굵은 글** 뒤"],
  ["앞¦ 가나 뒤", "Control+Delete", "앞¦ 뒤"],
  ["글¦⏎## 제목", "Control+Delete", "글¦제목"],
  ["글¦⏎**굵은** 글", "Control+Delete", "글¦**굵은** 글"],
  ["앞⏎글¦⏎## 제목", "Shift+Delete", "앞⏎¦## 제목"],
  ["- 글⏎⏎  둘째 문단¦", "Home", "- 글⏎⏎  ¦둘째 문단"],
  ["- 글⏎⏎  둘째 문단¦", "Home Home", "- 글⏎⏎¦  둘째 문단"],
  ["글¦⏎⏎- 가", "Control+Home", "¦글⏎⏎- 가"],
  ["# 가⏎⏎글¦", "Control+Home", "# ¦가⏎⏎글"],
  ["¦앞⏎- 가⏎- 나", "Shift+ArrowDown", "¦앞⏎¦- 가⏎- 나"],
  ["- ¦가⏎- 나", "Shift+ArrowDown", "- ¦가⏎- ¦나"],
  ["¦앞⏎- 가", "Shift+ArrowDown Delete", "¦- 가"],
  ["- ¦가⏎- 나", "Shift+ArrowDown Delete", "- ¦나"],
  ["글⏎- [ ] 연결 수¦", "Home", "글⏎- [ ] ¦연결 수"],
  ["글⏎- [ ] 연결 수¦", "Home Home", "글⏎¦- [ ] 연결 수"],
  ["글⏎- [ ] 연결 수¦", "Home Home Home", "글⏎¦- [ ] 연결 수"],
  ["글⏎- [ ] 연결 수¦", "Shift+Home", "글⏎- [ ] ¦연결 수¦"],
  ["글⏎- [ ] 연결 수¦", "Shift+Home Shift+Home", "글⏎¦- [ ] 연결 수¦"],
  ["글⏎## 가나다¦", "Shift+Home", "글⏎## ¦가나다¦"],
  ["글⏎**굵은** 글¦", "Shift+Home", "글⏎¦**굵은** 글¦"],
  ["글⏎> - [ ] 가나다¦", "Home", "글⏎> - [ ] ¦가나다"],
  ["글⏎- [ ] ¦", "Home", "글⏎¦- [ ] "],
  ["글⏎2026년 가나다¦", "Home", "글⏎¦2026년 가나다"],
];
test("the keys where a text begins or ends are undone at once", async ({ editor }) => {
  test.slow();
  await editor.open("");
  for (const [from, keys, to] of KEYS) {
    await call(editor, "put", lines(from));
    await press(editor, keys);
    expect.soft([from, keys, await marked(editor)]).toEqual([from, keys, to]);
    const before = from.replaceAll("¦", "");
    if (to.replaceAll("¦", "") !== before)
      expect.soft([from, keys, inLine(await call(editor, "undoOnce"))]).toEqual([from, keys, before]);
  }
});

const WALKED =
  "앞 글 하나 여기\n가운데 줄 여기 글\n\n글 **굵은 글** 다음 *기운* `코드`\n**굵은** 앞에 있다\n- 항목 글 **굵은**\n- [ ] 할 일 글 [이름](https://e.com/a)\n  이어진 줄이다\n1. 번호 글\n\n## 제목 글\n\n> 인용 글 `코드`\n> - 안의 항목\n\n> [!NOTE] 안내 글\n> 본문 글\n\n끝에 있는 글 하나\n끝 줄 하나 더\n";
test("the arrows pass each place of the source once", async ({ editor }) => {
  test.slow();
  await editor.open("");
  for (const note of [WALKED, `- ${long}\n`]) {
    for (const [key, begin] of [
      ["ArrowRight", 0],
      ["ArrowLeft", note.length],
    ] as const) {
      await call(editor, "put", `${note.slice(0, begin)}¦${note.slice(begin)}`);
      const seen: number[] = [];
      for (let i = 0; i < note.length; i++) {
        await press(editor, key);
        seen.push((await call(editor, "marked")).indexOf("¦"));
      }
      expect(seen).toEqual(Array.from(seen, (_, i) => (begin ? begin - i - 1 : i + 1)));
    }
  }
});

// Marks that open on the way make a line longer and wrap it anew: only a line without them can have further rows here.
const even = long.replace(/\]\(.*?\)|\*\*|[`[]/g, "");
for (const [name, note, step] of [
  ["short", WALKED, 1],
  ["wrapped", `앞 글 하나\n앞 줄\n\n- ${even}\n- [ ] ${even}\n\n${even}\n\n끝 글 하나\n끝 줄\n`, 5],
] as const) {
  test(`up, up, down, down comes back where no mark was seen, ${name} lines`, async ({ editor }) => {
    test.slow();
    await editor.open("");
    const all = note.split("\n");
    const first = `${all.slice(0, 2).join("\n")}\n`.length;
    const last = note.length - `${all.slice(-3).join("\n")}`.length;
    const other: string[] = [];
    let tried = 0;
    for (let at = first; at < last; at += step) {
      await call(editor, "put", `${note.slice(0, at)}¦${note.slice(at)}`);
      // A number is always seen, and the cursor comes to the text behind it.
      const begins = note.lastIndexOf("\n", at - 1) + 1;
      const inNumber = at < begins + (/^\d\. /.exec(note.slice(begins))?.[0].length ?? 0);
      const marks = await editor.page.locator(".cm-note-mark").allTextContents();
      if (inNumber || marks.some((text) => !/^\d/.test(text))) continue;
      tried++;
      await press(editor, "ArrowUp ArrowUp ArrowDown ArrowDown");
      const now = (await call(editor, "marked")).indexOf("¦");
      const near = (at: number) => inLine(`${note.slice(at - 10, at)}¦${note.slice(at, at + 10)}`);
      if (now !== at) other.push(`${near(at)} → ${near(now)}`);
    }
    expect(tried).toBeGreaterThan(30);
    expect(other).toEqual([]);
  });
}

test("Home and End in code, in front matter and in a further row are those of the source", async ({ editor }) => {
  const NOTES = [
    "글\n\n```\n  - [ ] 가나다¦\n```\n\n끝",
    "글\n\n    # 가나다¦\n\n끝",
    "---\n  - 가나다¦\n---\n글",
    "- 가\n\n  ```\n  ## 가¦나\n  ```",
  ];
  const seen: string[][] = [];
  for (const layer of ["source", "note"]) {
    await editor.open("", { layer });
    const found: string[] = [];
    for (const note of NOTES)
      for (const keys of ["Home", "Home Home", "Shift+Home", "Home End"]) {
        await call(editor, "put", note);
        await press(editor, keys);
        found.push(`${keys}: ${await marked(editor)}`);
      }
    seen.push(found);
  }
  expect(seen[1]).toEqual(seen[0]);

  await call(editor, "put", `글\n\n- ${long}¦`);
  const text = `글\n\n- ${long}`;
  const row = await call(editor, "letter", text.length - 5);
  await press(editor, "Home");
  const at = (await call(editor, "marked")).indexOf("¦");
  expect((await call(editor, "letter", at)).top).toBeCloseTo(row.top, 0);
  expect((await call(editor, "letter", at - 1)).top).toBeLessThan(row.top - 10);
  await press(editor, "End");
  expect((await call(editor, "marked")).indexOf("¦")).toBe(text.length);
});

test("the pointer takes the letters that were seen when it was pressed", async ({ editor }) => {
  const { mouse, keyboard } = editor.page;
  await editor.open("");
  const note =
    "가나다 라마바 **굵은 글자 여럿** 사아자 [링크 글](https://example.com/very/long/path) 차카타 파하\n\n## 제목 글\n\n- [ ] 할 일 글\n\n끝";
  const at = (text: string) => note.indexOf(text);
  const seen = async (text: string, back = 0) => call(editor, "letter", at(text) + back);
  const begin = () => call(editor, "put", `${note}¦`);
  const cursor = (place: number) => inLine(`${note.slice(0, place)}¦${note.slice(place)}`);
  const selected = (from: number, to: number) =>
    inLine(`${note.slice(0, from)}¦${note.slice(from, to)}¦${note.slice(to)}`);

  for (const word of ["크 글", "자 여럿", "카타", "목 글", "일 글"]) {
    await begin();
    // A hand that trembles by a pixel.
    const { left, middle } = await seen(word);
    await mouse.move(left + 1, middle);
    await mouse.down();
    await frames(editor);
    await mouse.move(left + 2, middle);
    await frames(editor);
    await mouse.up();
    await frames(editor);
    expect.soft(await marked(editor)).toBe(cursor(at(word)));
  }

  await begin();
  const [from, to] = [await seen("글자"), await seen("카타")];
  await mouse.move(from.left + 0.5, from.middle);
  await mouse.down();
  for (let i = 1; i <= 8; i++) {
    await mouse.move(from.left + ((to.left - from.left) * i) / 8 + 0.5, from.middle);
    await frames(editor);
  }
  // Nothing has moved under the pointer so far.
  expect((await editor.read()).shown).toContain("라마바 굵은 글자 여럿 사아자 링크 글 차카타");
  await mouse.up();
  await frames(editor);
  expect(await marked(editor)).toBe(selected(at("글자"), at("카타")));
  expect((await editor.read()).shown).toContain("**굵은 글자 여럿**");

  await begin();
  const word = await seen("글자", 1);
  await mouse.dblclick(word.left, word.middle);
  await frames(editor);
  expect(await marked(editor)).toBe(selected(at("글자"), at("글자") + 2));

  await begin();
  const shift = await seen("카타");
  await keyboard.down("Shift");
  await mouse.click(shift.left + 1, shift.middle);
  await keyboard.up("Shift");
  await frames(editor);
  expect(await marked(editor)).toBe(selected(at("카타"), note.length));
});

test("what is copied and cut is the source, and one undo brings it back", async ({ editor }) => {
  const { page } = editor;
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await editor.open("");
  const part = "**굵은 글** 가운데 [링크](https://e.com/a)\n> 인용\n- [ ] 일";
  await call(editor, "put", `앞 ¦${part}¦ 끝`);
  await press(editor, "Control+c");
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(part);
  await press(editor, "Control+x");
  expect((await editor.read()).text).toBe("앞  끝");
  expect(await call(editor, "undoOnce")).toBe(`앞 ${part} 끝`);
});

test("the further rows of a line begin under its text", async ({ editor }) => {
  await editor.open("");
  const heads = ["", "- ", "  - ", "    1. ", "    2. ", "- [ ] ", "  - [x] ", "> ", "> - ", ">   - [ ] "];
  const note = heads.map((head) => head + long).join("\n");
  await call(editor, "put", `${note}\n\n끝¦`);
  let from = 0;
  for (const head of heads) {
    const text = from + head.length;
    from += head.length + long.length + 1;
    const first = await call(editor, "letter", text);
    let at = text + 1;
    let next = first;
    while (next.top < first.top + 10) next = await call(editor, "letter", ++at);
    expect.soft(Math.abs(next.left - first.left), JSON.stringify(head)).toBeLessThanOrEqual(2.5);
  }
});

test("marks stay hidden while the parser comes late", async ({ editor }) => {
  const parts = [...Array(12).keys()].map(
    (i) => `## 제목 ${i}\n\n앞 **굵은 글 ${i}** 가운데 \`코드\` 뒤 [링크](https://example.com/${i})`,
  );
  const before = Array.from({ length: 200 }, (_, i) => `문단 ${i} 의 **글** 하나`).join("\n\n");
  const note = `${before}\n\n첫 문단 ¦\n\n${parts.join("\n\n")}\n`;
  await editor.open("");
  await call(editor, "put", note);
  const drawn = () =>
    editor.page.evaluate(() =>
      ["strong", "heading", "link", "code"].map((name) => document.querySelectorAll(`.cm-note-${name}`).length),
    );
  const first = await drawn();
  expect(first.every((count) => count > 2)).toBe(true);
  await call(editor, "late", true);
  await editor.ime.type("하나 한글", { onStep: async () => expect(await drawn()).toEqual(first) });
  await call(editor, "late", false);
  expect((await editor.read()).text).toBe(note.replace("¦", "하나 한글"));
});

test("a press on a box changes one letter and leaves the cursor", async ({ editor }) => {
  const { page } = editor;
  await editor.open("- [ ] 할 일\n- [x] 끝난 일\n1. [ ] 셋째\n\n글");
  await call(editor, "put", "- [ ] 할 일\n- [x] 끝난 일\n1. [ ] 셋째\n\n글¦");
  const boxes = page.getByRole("checkbox", { name: "할 일" });
  await expect(boxes).toHaveCount(3);
  await boxes.nth(0).click();
  expect(await marked(editor)).toBe("- [x] 할 일⏎- [x] 끝난 일⏎1. [ ] 셋째⏎⏎글¦");
  await expect(boxes.nth(0)).toBeChecked();
  await boxes.nth(1).click();
  await boxes.nth(2).click();
  expect(await marked(editor)).toBe("- [x] 할 일⏎- [ ] 끝난 일⏎1. [x] 셋째⏎⏎글¦");
  await expect(boxes.nth(1)).not.toBeChecked();
  expect(await editor.undoAll()).toBe("- [ ] 할 일\n- [x] 끝난 일\n1. [ ] 셋째\n\n글");
  await expect(boxes.nth(1)).toBeChecked();

  await editor.open("- [ ] 할 일", { readOnly: true });
  await expect(boxes).toBeDisabled();
});
