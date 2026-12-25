/** Moving, copying, indenting and deleting blocks of the edit view: by key, by the menu and by the handle. */
import type { Locator } from "@playwright/test";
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

const menu = ({ page }: EditorPage) => page.getByRole("menu", { name: "블록 메뉴" });
const grip = ({ page }: EditorPage) => page.getByTitle("누르면 블록 메뉴, 끌면 옮기기");
const drop = ({ page }: EditorPage) => page.locator(".cm-note-drop");
/** The first line with this text. */
const lineOf = ({ page }: EditorPage, text: string) => page.locator(".cm-line", { hasText: text }).first();
async function boxOf(node: Locator) {
  const { x, y, width, height } = (await node.boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
  return { x, y, right: x + width, bottom: y + height, middle: y + height / 2 };
}

test("the menu key moves a block, and a letter typed right then goes into it", async ({ editor }) => {
  const { page, ime } = editor;
  for (const keys of ["ContextMenu", "Shift+F10"]) {
    await editor.open("", { views: true });
    await call(editor, "put", lines("하나⏎⏎둘¦⏎⏎셋⏎"));
    const line = await boxOf(lineOf(editor, "둘"));
    await press(editor, keys);
    await expect(menu(editor).getByRole("menuitem").first()).toBeFocused();
    const { x, y } = await boxOf(menu(editor));
    expect(Math.abs(x - line.x)).toBeLessThan(3);
    expect(y - line.bottom).toBeGreaterThanOrEqual(-1);
    expect(y - line.bottom).toBeLessThan(12);
    await press(editor, "ArrowDown");
    // The menu moves its focus a moment after the key.
    await expect(menu(editor).getByRole("menuitem").nth(1)).toBeFocused();
    await press(editor, "Enter");
    await ime.type("의");
    expect(await marked(editor), keys).toBe("둘의¦⏎⏎하나⏎⏎셋⏎");
    await expect(menu(editor)).toHaveCount(0);
    await expect(page.locator(".cm-content")).toBeFocused();
  }
});

test("the menu changes the kind of a block and leaves out what is not possible", async ({ editor }) => {
  await editor.open("", { views: true });
  await call(editor, "put", lines("할 일¦⏎"));
  await press(editor, "ContextMenu");
  await expect(menu(editor).getByRole("menuitem", { name: "옮기기" })).toHaveCount(0);
  await press(editor, "ArrowRight");
  const kinds = editor.page.getByRole("menuitem", { name: "제목 1단계" });
  await expect(kinds).toBeFocused();
  await expect(editor.page.getByRole("menuitem", { name: "본문" })).toHaveCount(0);
  await editor.page.getByRole("menuitem", { name: "할 일" }).click();
  expect(await marked(editor)).toBe("- [ ] 할 일¦⏎");
  await expect(editor.page.locator(".cm-content")).toBeFocused();
});

const PLACES = `# 큰 제목

첫 글

${"가운데 글\n\n".repeat(12)}### 작은 제목

${"길어서 여러 줄이 되는 글 ".repeat(30)}

- 점
  - 안의 점
- [ ] 할 일

\`\`\`js
const code = 1;
\`\`\`

끝의 글
`;
for (const zoom of [1, 1.5])
  test(`the handle is level with the first letter and covers no text at ${zoom * 100}%`, async ({ editor }) => {
    await editor.open(PLACES, { zoom });
    for (const text of ["큰 제목", "첫 글", "작은 제목", "길어서", "안의 점", "할 일", "const", "끝의 글"]) {
      const line = lineOf(editor, text);
      await line.scrollIntoViewIfNeeded();
      const seen = await boxOf(line);
      await editor.page.mouse.move(seen.right - 40, seen.y + 10);
      // The fence is where the code begins.
      const first = PLACES.indexOf(text === "const" ? "```" : text);
      await expect(async () => {
        const letter = await call(editor, "letter", first);
        const { middle, right } = await boxOf(grip(editor));
        expect(Math.abs(middle - letter.middle), text).toBeLessThan(1);
        expect(right, text).toBeLessThanOrEqual(seen.x);
      }).toPass({ timeout: 3000 });
    }
  });

/** Goes to the line with `text` and from there to the handle of its block. */
async function reach(editor: EditorPage, text: string) {
  const { mouse } = editor.page;
  const line = await boxOf(lineOf(editor, text));
  await mouse.move(line.right - 40, line.middle);
  await expect(async () => {
    const { middle } = await boxOf(grip(editor));
    expect(Math.abs(middle - line.middle)).toBeLessThan(20);
  }).toPass({ timeout: 3000 });
  const { x, middle } = await boxOf(grip(editor));
  await mouse.move(x + 8, middle);
}
async function takeHold(editor: EditorPage, text: string) {
  await reach(editor, text);
  await editor.page.mouse.down();
}
/** Goes on to the upper or the lower half of the line with `text`, with the button held. */
async function dragTo({ page }: EditorPage, line: Locator, part: "upper" | "lower") {
  const { x, y, bottom } = await boxOf(line);
  await page.mouse.move(x + 60, part === "upper" ? y + 4 : bottom - 4, { steps: 4 });
}

const THREE = "하나⏎⏎둘¦⏎⏎셋⏎";
for (const zoom of [1, 1.5])
  test(`a press on the handle opens the menu and makes no transaction, ${zoom * 100}%`, async ({ editor }) => {
    const { page } = editor;
    await editor.open("", { views: true, zoom });
    await call(editor, "put", lines(THREE));
    await reach(editor, "셋");
    const from = await boxOf(grip(editor));
    await call(editor, "transactions");
    await page.mouse.down();
    await page.mouse.up();
    await expect(menu(editor)).toBeVisible();
    expect(await call(editor, "transactions")).toBe(0);
    const { x, y } = await boxOf(menu(editor));
    expect(Math.abs(x - from.x)).toBeLessThan(3);
    expect(Math.abs(y - from.bottom)).toBeLessThan(3);
    const kinds = menu(editor).getByRole("menuitem", { name: "유형 바꾸기" });
    await kinds.hover();
    const { right } = await boxOf(kinds);
    const beside = await boxOf(page.getByRole("menu", { name: "유형 바꾸기" }));
    expect(Math.abs(beside.x - right)).toBeLessThan(12);
    await press(editor, "Escape");
    await expect(menu(editor)).toHaveCount(0);
    await expect(page.locator(".cm-content")).toBeFocused();

    await takeHold(editor, "셋");
    await page.mouse.up();
    await menu(editor).getByRole("menuitem", { name: "위로 옮기기" }).click();
    // The cursor was not in that block, and stays where it was.
    expect(await marked(editor)).toBe("하나⏎⏎셋⏎⏎둘¦⏎");
  });

test("a block is dragged to the line that is shown, and one undo brings it back", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("", { views: true });
  await call(editor, "put", lines(THREE));
  await takeHold(editor, "셋");
  await dragTo(editor, lineOf(editor, "하나"), "lower");
  await expect(drop(editor)).toBeVisible();
  const { y } = await boxOf(drop(editor));
  const [above, below] = [await boxOf(lineOf(editor, "하나")), await boxOf(lineOf(editor, "둘"))];
  expect(Math.abs(y + 1 - (above.bottom + below.y) / 2)).toBeLessThan(1.5);
  // The pointer is over the text, and still looks like a drag.
  const cursor = () =>
    page.evaluate(([x, y]) => getComputedStyle(document.elementFromPoint(x, y) as Element).cursor, [
      below.x + 60,
      below.middle,
    ] as const);
  expect(await cursor()).toBe("grabbing");
  await page.mouse.up();
  expect(await marked(editor)).toBe("하나⏎⏎셋⏎⏎둘¦⏎");
  await expect(drop(editor)).toBeHidden();
  await ime.type("의");
  expect(await marked(editor)).toBe("하나⏎⏎셋⏎⏎둘의¦⏎");
  await call(editor, "undoOnce");
  expect(await call(editor, "undoOnce")).toBe(lines(THREE).replace("¦", ""));
});

test("a drag ends the open syllable first, which then stands in the text once", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("", { views: true });
  // The block with the open syllable, and another one.
  for (const [taken, to, want] of [
    ["둘", "하나", "둘의¦⏎⏎하나⏎⏎셋⏎"],
    ["셋", "하나", "셋⏎⏎하나⏎⏎둘의¦⏎"],
  ] as const) {
    await call(editor, "put", lines(THREE));
    await ime.type("의", { finish: false });
    const { ends } = await editor.read();
    await takeHold(editor, taken);
    expect((await editor.read()).ends, "a press alone leaves it open").toBe(ends);
    await dragTo(editor, lineOf(editor, to), "upper");
    await expect(drop(editor)).toBeVisible();
    expect((await editor.read()).ends).toBe(ends + 1);
    await page.mouse.up();
    expect(await marked(editor)).toBe(want);
    expect(await call(editor, "undoOnce")).toBe(lines("하나⏎⏎둘의⏎⏎셋⏎"));
    await expect(page.locator(".cm-content")).toBeFocused();
    await ime.type("가");
    expect(await marked(editor)).toBe("하나⏎⏎둘의가¦⏎⏎셋⏎");
  }
  expect((await editor.read()).failed).toBe(0);
});

test("an item that is dragged out of its list goes to the end of the list", async ({ editor }) => {
  await editor.open("", { views: true });
  await call(editor, "put", lines("위⏎⏎1. 가⏎2. 나⏎   - 안⏎3. 다⏎⏎아래¦⏎"));
  await takeHold(editor, "가");
  await dragTo(editor, lineOf(editor, "아래"), "lower");
  await expect(drop(editor)).toBeVisible();
  await editor.page.mouse.up();
  expect(await marked(editor)).toBe("위⏎⏎1. 나⏎   - 안⏎2. 다⏎3. 가⏎⏎아래¦⏎");
  // The only item of a list has nowhere to go.
  await takeHold(editor, "안");
  await dragTo(editor, lineOf(editor, "위"), "upper");
  await expect(editor.page.locator(".cm-note-handle")).toHaveAttribute("data-drag", "no");
  await expect(drop(editor)).toBeHidden();
  await editor.page.mouse.up();
  expect(await marked(editor)).toBe("위⏎⏎1. 나⏎   - 안⏎2. 다⏎3. 가⏎⏎아래¦⏎");
});

test("each way out of a drag leaves the block where it is", async ({ editor }) => {
  const { page } = editor;
  const outside = `${lines(THREE).replace("¦", "")}\n밖에서 온 글\n`;
  const ways: [string, () => Promise<unknown>, string][] = [
    ["Esc", () => page.keyboard.press("Escape"), THREE],
    ["another window", () => page.evaluate(() => window.dispatchEvent(new Event("blur"))), THREE],
    ["text from outside", () => editor.outside(outside), `${THREE}⏎밖에서 온 글⏎`],
    ["the edit right taken away", () => call(editor, "take"), `${THREE}⏎밖에서 온 글⏎`],
  ];
  await editor.open("", { views: true });
  await call(editor, "put", lines(THREE));
  await expect.poll(async () => (await editor.read()).saved).toBe(lines(THREE).replace("¦", ""));
  for (const [way, end, want] of ways) {
    await takeHold(editor, "셋");
    await dragTo(editor, lineOf(editor, "하나"), "upper");
    await expect(drop(editor), way).toBeVisible();
    await end();
    await expect(drop(editor), way).toBeHidden();
    await dragTo(editor, lineOf(editor, "둘"), "upper");
    await expect(drop(editor), way).toBeHidden();
    await page.mouse.up();
    expect(await marked(editor), way).toBe(want);
    await expect(menu(editor), way).toHaveCount(0);
  }
  // Another window has the note now: this one shows no handle.
  await page.mouse.move(400, (await boxOf(lineOf(editor, "둘"))).middle);
  await expect(grip(editor)).toBeHidden();
  expect((await editor.read()).failed).toBe(0);
});

test("a release outside the editor ends the drag at the line that was shown", async ({ editor }) => {
  const { page } = editor;
  await editor.open("", { views: true });
  await call(editor, "put", lines(THREE));
  await takeHold(editor, "셋");
  const button = await boxOf(page.getByRole("button", { name: "원문", exact: true }));
  await page.mouse.move(button.x + 5, button.middle, { steps: 4 });
  await expect(drop(editor)).toBeVisible();
  await page.mouse.up();
  expect(await marked(editor)).toBe("셋⏎⏎하나⏎⏎둘¦⏎");
  // The button under the pointer was not pressed.
  await expect(page.locator(".cm-content")).toBeFocused();
  await dragTo(editor, lineOf(editor, "둘"), "lower");
  await expect(drop(editor)).toBeHidden();
});

test("a drag scrolls a long note at its lower and its upper end", async ({ editor }) => {
  const { page } = editor;
  const blocks = Array.from({ length: 80 }, (_, index) => `글 ${index + 1}.`);
  await editor.open("", { views: true });
  await call(editor, "put", `¦${blocks.join("\n\n")}\n`);
  await takeHold(editor, "글 1.");
  const { x, bottom } = await boxOf(page.locator(".cm-scroller"));
  await page.mouse.move(x + 200, bottom - 4, { steps: 4 });
  await expect(lineOf(editor, "글 80.")).toBeInViewport({ timeout: 20_000 });
  await dragTo(editor, lineOf(editor, "글 80."), "lower");
  await page.mouse.up();
  expect((await editor.read()).text).toBe(`${[...blocks.slice(1), blocks[0]].join("\n\n")}\n`);
  await takeHold(editor, "글 80.");
  await page.mouse.move(x + 200, (await boxOf(page.locator(".cm-scroller"))).y + 4, { steps: 4 });
  await expect(lineOf(editor, "글 2.")).toBeInViewport({ timeout: 20_000 });
  await press(editor, "Escape");
  await page.mouse.up();
  expect((await editor.read()).text).toBe(`${[...blocks.slice(1), blocks[0]].join("\n\n")}\n`);
});

test("a note that is only read has no handle and no menu", async ({ editor }) => {
  const { page } = editor;
  await editor.open(lines("하나⏎⏎둘⏎"), { readOnly: true });
  const { x, middle } = await boxOf(lineOf(editor, "둘"));
  await page.mouse.move(x + 60, middle);
  await page.mouse.move(x + 80, middle);
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await expect(grip(editor)).toBeHidden();
  await lineOf(editor, "둘").click();
  await press(editor, "Shift+F10");
  await expect(menu(editor)).toHaveCount(0);
});
