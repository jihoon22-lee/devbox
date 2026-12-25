/** Moving, copying, indenting and deleting blocks of the edit view by key. */
import { call, type EditorPage, expect, test } from "./editor-page";

const inLine = (text: string) => text.replaceAll("\n", "⏎");
const lines = (text: string) => text.replaceAll("⏎", "\n");
async function press({ page }: EditorPage, keys: string) {
  for (const key of keys.split(" ").filter(Boolean)) await page.keyboard.press(key);
}
/** The text with its cursor, in one line. */
const marked = async (editor: EditorPage) => inLine(await call(editor, "marked"));

const LIST = "1. 가⏎2. 나¦⏎   - 안⏎3. 다⏎";
const TIGHT = "글⏎| 가 |⏎|---|⏎| 1¦ |⏎";
/** The note with its cursor, the keys and the note then. */
const KEYS: [string, string, string][] = [
  ["하나⏎⏎둘 **굵¦은** 글⏎⏎셋⏎", "Alt+ArrowUp", "둘 **굵¦은** 글⏎⏎하나⏎⏎셋⏎"],
  ["하나⏎⏎둘 **굵¦은** 글⏎⏎셋⏎", "Alt+ArrowDown", "하나⏎⏎셋⏎⏎둘 **굵¦은** 글⏎"],
  ["하나⏎⏎둘¦⏎⏎셋⏎", "Alt+ArrowUp Alt+ArrowDown Alt+ArrowDown", "하나⏎⏎셋⏎⏎둘¦⏎"],
  [LIST, "Alt+ArrowUp", "1. 나¦⏎   - 안⏎2. 가⏎3. 다⏎"],
  [LIST, "Alt+ArrowDown", "1. 가⏎2. 다⏎3. 나¦⏎   - 안⏎"],
  [LIST, "Shift+Alt+ArrowDown", "1. 가⏎2. 나⏎   - 안⏎3. ¦나⏎   - 안⏎4. 다⏎"],
  [LIST, "Shift+Alt+ArrowUp", "1. 가⏎2. 나¦⏎   - 안⏎3. 나⏎   - 안⏎4. 다⏎"],
  [LIST, "Control+Shift+K", "1. 가⏎2. ¦다⏎"],
  [TIGHT, "Alt+ArrowUp", "| 가 |⏎|---|⏎| 1¦ |⏎⏎글⏎"],
  [LIST, "Tab", "1. 가⏎   1. 나¦⏎      - 안⏎2. 다⏎"],
  [LIST, "Control+]", "1. 가⏎   1. 나¦⏎      - 안⏎2. 다⏎"],
  ["- 가¦⏎", "Enter Tab", "- 가⏎  - ¦⏎"],
  ["- 가⏎  - ¦나⏎  - 다⏎", "Shift+Tab", "- 가⏎- ¦나⏎  - 다⏎"],
  ["- 가⏎  - ¦나⏎  - 다⏎", "Control+[", "- 가⏎- ¦나⏎  - 다⏎"],
  ["# 제¦목⏎본문⏎", "Shift+Alt+ArrowDown", "# 제목⏎⏎# ¦제목⏎본문⏎"],
  ["하나⏎¦⏎둘⏎", "Alt+ArrowUp Shift+Alt+ArrowDown Control+Shift+K", "하나⏎¦⏎둘⏎"],
  ["- [ ] 할 일¦⏎", "Control+Enter", "- [x] 할 일¦⏎"],
  ["---⏎title: 가⏎---⏎¦본문", "Backspace", "---⏎title: 가⏎---⏎¦본문"],
];

test("each key changes the one block and leaves the cursor at its letter", async ({ editor }) => {
  await editor.open("");
  for (const [note, keys, want] of KEYS) {
    await call(editor, "put", lines(note));
    await press(editor, keys);
    expect.soft(await marked(editor), `${keys} in ${note}`).toBe(want);
    await editor.undoAll();
    expect.soft((await editor.read()).text, `undone: ${keys} in ${note}`).toBe(lines(note).replace("¦", ""));
  }
  expect((await editor.read()).failed).toBe(0);
});

test("Tab leaves the editor from text, and from a list right after Esc", async ({ editor }) => {
  const content = editor.page.locator(".cm-content");
  for (const [note, keys] of [
    ["글¦⏎", "Tab"],
    ["- 가⏎- 나¦⏎", "Escape Tab"],
    ["- 가⏎  - 나¦⏎", "Escape Shift+Tab"],
  ] as const) {
    await editor.open("", { views: true });
    await call(editor, "put", lines(note));
    await expect(content).toBeFocused();
    await press(editor, keys);
    await expect(content, `${keys} in ${note}`).not.toBeFocused();
    expect(await marked(editor)).toBe(note);
  }
  // In a list, too, the bubble of a link is a key away.
  await editor.open("", { views: true });
  await call(editor, "put", "- [이름¦](https://e.com)");
  await press(editor, "Escape Tab");
  await expect(editor.page.getByRole("button", { name: "열기" })).toBeFocused();
});

test("a key moves the block right after the Enter that ended a syllable, and not before", async ({ editor }) => {
  await editor.open("");
  await call(editor, "put", lines("하나⏎⏎둘¦⏎"));
  await editor.ime.type("의", { finish: false });
  await press(editor, "Alt+ArrowUp");
  expect((await editor.read()).text).toBe(lines("하나⏎⏎둘의⏎"));
  await editor.ime.enter("swallowed");
  await press(editor, "Alt+ArrowUp");
  expect(await marked(editor)).toBe("둘의¦⏎⏎하나⏎");
});

test("no key changes a note that is only read", async ({ editor }) => {
  const note = lines("하나⏎⏎둘⏎이어서⏎");
  await editor.open(note, { readOnly: true });
  await editor.page.locator(".cm-line", { hasText: "이어서" }).click();
  await press(editor, "Alt+ArrowUp Alt+ArrowDown Shift+Alt+ArrowDown Control+Shift+K Control+Enter Control+]");
  expect((await editor.read()).text).toBe(note);
});

test("over two blocks nothing moves, and the button of the notice leads to the source", async ({ editor }) => {
  const { page } = editor;
  const note = "하¦나⏎⏎둘¦⏎⏎셋⏎";
  await editor.open("", { views: true });
  await call(editor, "put", lines(note));
  // Twice: there is one notice.
  await press(editor, "Alt+ArrowDown Alt+ArrowDown");
  expect(await marked(editor)).toBe(note);
  const notice = page.getByRole("status").filter({ hasText: "블록 하나에서만 할 수 있습니다." });
  await expect(notice).toHaveCount(1);
  await notice.getByRole("button", { name: "원문으로 보기" }).click();
  await expect(page.getByRole("button", { name: "원문", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(notice).toHaveCount(0);
  expect(await marked(editor)).toBe(note);
});

test("in the source view the keys move lines as before", async ({ editor }) => {
  await editor.open("", { views: true });
  await editor.page.getByRole("button", { name: "원문", exact: true }).click();
  await call(editor, "put", lines("| 가 |⏎|---|⏎| 1¦ |⏎글⏎"));
  await press(editor, "Alt+ArrowUp");
  expect(await marked(editor)).toBe("| 가 |⏎| 1¦ |⏎|---|⏎글⏎");
  await press(editor, "Shift+Alt+ArrowDown");
  expect(await marked(editor)).toBe("| 가 |⏎| 1 |⏎| 1¦ |⏎|---|⏎글⏎");
});
