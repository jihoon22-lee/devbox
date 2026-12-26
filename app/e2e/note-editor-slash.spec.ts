/** The list of blocks behind `/` and [+] in the edit view. */
import { call, type EditorPage, expect, test } from "./editor-page";

const inLine = (text: string) => text.replaceAll("\n", "⏎");
const lines = (text: string) => text.replaceAll("⏎", "\n");
/** The text with its cursor, in one line. */
const marked = async (editor: EditorPage) => inLine(await call(editor, "marked"));
const list = ({ page }: EditorPage) => page.getByRole("listbox", { name: "넣을 블록" });
const names = (editor: EditorPage) => list(editor).getByRole("option").allTextContents();
const chosen = (editor: EditorPage) => list(editor).getByRole("option", { selected: true });
const content = ({ page }: EditorPage) => page.locator(".cm-content");
const put = (editor: EditorPage, note: string) => call(editor, "put", lines(note));
/** The list closes a beat after the editor has lost the focus or the text. */
const settled = ({ page }: EditorPage) => page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 30)));

const TABLE = "¦|  |  |⏎|---|---|⏎|  |  |";

test("a slash opens the list where a block can begin", async ({ editor }) => {
  await editor.open("");
  for (const [note, count] of [
    ["¦", 18],
    ["가⏎⏎¦⏎⏎나", 18],
    ["가⏎¦⏎나", 18],
    // A rule cannot be in an item.
    ["- ¦", 16],
    ["- 가⏎  1. ¦", 16],
    ["> ¦", 17],
  ] as const) {
    await put(editor, note);
    await editor.ime.type("/");
    await expect(list(editor).getByRole("option"), note).toHaveCount(count);
    expect(await marked(editor)).toBe(note.replace("¦", "/¦"));
  }
});

test("a database at the last slash leaves a line below and undoes in one step", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("", { views: true });
  const offer = async () => {
    await ime.type("/데이터");
    await expect(chosen(editor)).toHaveText("데이터베이스");
    await page.keyboard.press("Enter");
    return page.getByRole("dialog", { name: "새 데이터베이스" });
  };
  await put(editor, "앞⏎⏎¦");
  const dialog = await offer();
  await expect(dialog.getByLabel("이름")).toHaveValue("note");
  await expect(dialog.getByRole("combobox")).toHaveCount(0);
  await dialog.getByRole("button", { name: "취소" }).click();
  await expect(list(editor)).toHaveCount(0);
  expect((await editor.read()).text).toBe("앞\n\n/데이터");
  await put(editor, "앞⏎⏎¦  ");
  await offer();
  await dialog.getByRole("textbox", { name: "ID", exact: true }).fill("ops");
  const insert = dialog.getByRole("button", { name: "넣기" });
  await call(editor, "holdIdCheck", true);
  await insert.click();
  await expect(insert).toHaveAttribute("aria-disabled", "true");
  await expect(insert).toBeFocused();
  await call(editor, "holdIdCheck", false);
  const box = page.locator(".cm-note-database");
  await expect(box).toBeVisible();
  await expect.poll(() => box.evaluate((node) => node.contains(document.activeElement))).toBe(true);
  await page.keyboard.press("Escape");
  const inserted = (await editor.read()).text;
  expect(inserted).toContain('"id": "ops"');
  expect(inserted.endsWith("\n```  \n")).toBe(true);
  expect(await marked(editor)).toBe(inLine(inserted) + "¦");
  await page.keyboard.press("Control+z");
  expect((await editor.read()).text).toBe("앞\n\n/데이터  ");
  for (const note of ["- ¦", inLine(inserted) + "¦"]) {
    await put(editor, note);
    await ime.type("/");
    await expect(list(editor)).toBeVisible();
    expect(await names(editor)).not.toContain("데이터베이스");
  }
});

test("elsewhere a slash is a letter, and Enter breaks the line", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("");
  for (const [note, typed] of [
    ["```⏎¦⏎```", "/표"],
    ["글⏎⏎    ¦", "/표"],
    ["`말 ¦` 끝", "/표"],
    ["`말⏎¦⏎끝`", "/표"],
    ["---⏎title: 가⏎¦⏎---⏎본문", "/표"],
    ["¦", "https:/"],
    ["¦", "[[배포/표"],
    ["하나¦", "/표"],
    ["1 ¦", "/ 2"],
    ["<div>⏎¦⏎</div>", "/표"],
    ["- [ ] ¦", "/표"],
    ["| 가 |⏎|---|⏎| ¦ |", "/표"],
    ["| 가 |⏎|---|⏎¦", "/표"],
    ["# ¦", "/표"],
    ["¦ 뒤의 글", "/표"],
    // A path, and a word that is no block.
    ["¦", "/usr/bin"],
    ["¦", "/2026"],
  ] as const) {
    await put(editor, note);
    await ime.type(typed);
    // The editor closes the brackets of a link.
    expect((await marked(editor)).replace("¦]]", "¦"), note).toBe(note.replace("¦", `${typed}¦`));
    await expect(list(editor), `${typed} in ${note}`).toHaveCount(0);
  }
  // Nothing is lost, and nothing swallows the key.
  await page.keyboard.press("Enter");
  expect(await marked(editor)).toBe("/2026⏎¦");
});

test("text that was not typed opens nothing, also when more is typed", async ({ editor }) => {
  const { page, ime } = editor;
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await editor.open("");
  await put(editor, "¦");
  await page.evaluate(() => navigator.clipboard.writeText("/"));
  await page.keyboard.press("Control+v");
  await ime.type("표");
  expect(await marked(editor)).toBe("/표¦");
  await expect(list(editor)).toHaveCount(0);
  await put(editor, "/표⏎¦");
  await page.keyboard.press("ArrowLeft");
  await expect(list(editor)).toHaveCount(0);
});

test("the list follows each jamo without being drawn again, and the composition is not touched", async ({ editor }) => {
  await editor.open("");
  await put(editor, "글⏎⏎¦");
  const seen: string[] = [];
  await editor.ime.type("/제목", {
    finish: false,
    onStep: async (step) => {
      if (step === 1) await list(editor).evaluate((node) => node.setAttribute("data-first", ""));
      seen.push((await names(editor)).join());
    },
  });
  const headings = [1, 2, 3, 4, 5, 6].map((level) => `제목 ${level}단계`);
  // Also by another word: `줄` is one for a rule.
  expect(seen[1]).toBe([...headings.slice(0, 3), "접는 안내", ...headings.slice(3), "구분선"].join());
  expect(seen.at(-1)).toBe(headings.join());
  await expect(list(editor)).toHaveAttribute("data-first", "");
  const { id, active, first } = await editor.page.evaluate(() => ({
    id: document.querySelector("[role=listbox]")?.id,
    active: document.querySelector(".cm-content")?.getAttribute("aria-activedescendant"),
    first: document.querySelector("[role=option]")?.id,
  }));
  await expect(content(editor)).toHaveAttribute("aria-controls", id ?? "");
  expect(active).toBe(first);
  expect(await editor.read()).toMatchObject({ starts: 2, ends: 1, failed: 0, text: "글\n\n/제목" });
  await editor.ime.commit();
  expect(await editor.read()).toMatchObject({ starts: 2, ends: 2, failed: 0, text: "글\n\n/제목" });
});

test("Enter that ends a syllable only does that, and the next one puts the block in", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("");
  for (const order of ["swallowed", "passes", "after"] as const) {
    await put(editor, "글⏎⏎¦");
    await ime.type("/표", { finish: false });
    await expect(chosen(editor)).toHaveText("표");
    expect(await editor.read()).toMatchObject({ starts: 1, ends: 0, failed: 0 });
    await ime.enter(order);
    expect(await editor.read()).toMatchObject({ starts: 1, ends: 1, failed: 0 });
    if (order !== "after") {
      expect(await marked(editor), order).toBe("글⏎⏎/표¦");
      await expect(chosen(editor)).toHaveText("표");
      await page.keyboard.press("Enter");
    }
    await expect(list(editor)).toHaveCount(0);
    expect(await marked(editor), order).toBe(`글⏎⏎${TABLE}`);
    await expect(page.getByRole("textbox", { name: "머리글 1열", exact: true })).toBeFocused();
    // One step brings the word back, and typing on brings back the list.
    await call(editor, "undoOnce");
    expect(await marked(editor), order).toBe("글⏎⏎/표¦");
    await expect(list(editor)).toHaveCount(0);
  }
  await page.keyboard.press("Backspace");
  await ime.type("인");
  await page.keyboard.press("Tab");
  expect(await marked(editor)).toBe("글⏎⏎> ¦");

  await put(editor, "글⏎⏎¦");
  await ime.type("/표", { finish: false });
  await ime.enter("after");
  await page.keyboard.press("x");
  expect((await editor.read()).text).toBe(lines("글⏎⏎| x |  |⏎|---|---|⏎|  |  |"));
});

test("arrows go round, and one that ends a syllable goes one step", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("");
  await put(editor, "¦");
  await ime.type("/제", { finish: false });
  await expect(chosen(editor)).toHaveText("제목 1단계");
  await ime.arrow("ArrowDown");
  expect(await marked(editor)).toBe("/제¦");
  await expect(chosen(editor)).toHaveText("제목 2단계");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await expect(chosen(editor)).toHaveText("제목 6단계");
  await page.keyboard.press("ArrowDown");
  await expect(chosen(editor)).toHaveText("제목 1단계");
  // The last one is under the lower edge of the eight that are seen.
  await put(editor, "¦");
  await ime.type("/");
  await page.keyboard.press("ArrowUp");
  await expect(chosen(editor)).toHaveText("제목 6단계");
  const [box, item] = [await list(editor).boundingBox(), await chosen(editor).boundingBox()];
  expect((item?.y ?? 0) + (item?.height ?? 0)).toBeLessThanOrEqual((box?.y ?? 0) + (box?.height ?? 0));
  expect(box?.height).toBeLessThan(9 * (item?.height ?? 0));
});

test("Esc closes the list for that slash, and a blank or no match only for now", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("");
  await put(editor, "¦");
  await ime.type("/표");
  await page.keyboard.press("Escape");
  await expect(list(editor)).toHaveCount(0);
  await ime.type("시");
  await expect(list(editor)).toHaveCount(0);
  await page.keyboard.press("Enter");
  expect(await marked(editor)).toBe("/표시⏎¦");
  await ime.type("/");
  await expect(list(editor)).toBeVisible();
  await ime.type("없");
  await expect(list(editor)).toHaveCount(0);
  await page.keyboard.press("Backspace");
  await expect(list(editor)).toBeVisible();
  await page.keyboard.type(" ");
  await expect(list(editor)).toHaveCount(0);

  await put(editor, "¦");
  await ime.type("/h");
  await expect(list(editor)).toBeVisible();
  await call(editor, "breakHistory");
  await ime.type("z");
  await expect(list(editor)).toHaveCount(0);
  expect(await call(editor, "undoOnce")).toBe("/h");
  await expect(list(editor)).toHaveCount(0);
  await page.keyboard.press("Enter");
  expect(await marked(editor)).toBe("/h⏎¦");
});

test("the mouse puts a block in, also in the middle of a syllable, and a press elsewhere closes the list", async ({
  editor,
}) => {
  const { page, ime } = editor;
  await editor.open("");
  await put(editor, "가⏎¦⏎나");
  await ime.type("/");
  await list(editor).getByRole("option", { name: "제목 2단계" }).click();
  expect(await marked(editor)).toBe("가⏎## ¦⏎나");
  await expect(content(editor)).toBeFocused();

  await put(editor, "¦");
  await ime.type("/제", { finish: false });
  await list(editor).getByRole("option", { name: "제목 3단계" }).click();
  await expect.poll(() => marked(editor)).toBe("### ¦");
  expect(await editor.read()).toMatchObject({ starts: 1, ends: 1, failed: 0 });
  await ime.type("글");
  expect(await marked(editor)).toBe("### 글¦");
  expect(await call(editor, "undoOnce")).toBe("### ");
  expect(await call(editor, "undoOnce")).toBe("/제");

  await put(editor, "¦");
  await ime.type("/");
  await page.evaluate(() => {
    const field = document.createElement("input");
    document.body.append(field);
    field.focus();
  });
  await expect(list(editor)).toHaveCount(0);
  expect((await editor.read()).failed).toBe(0);
});

test("a list of notes and the list of blocks never stand together", async ({ editor }) => {
  await editor.open("", { views: true });
  await put(editor, "¦");
  await editor.ime.type("[[배포/");
  await expect(editor.page.getByRole("listbox")).toHaveCount(0);
  await put(editor, "¦");
  await editor.ime.type("[[배포");
  await expect(editor.page.getByRole("listbox")).toHaveCount(1);
  await expect(list(editor)).toHaveCount(0);
});

const plus = ({ page }: EditorPage) => page.getByTitle("블록 넣기");
const grip = ({ page }: EditorPage) => page.getByTitle("누르면 블록 메뉴, 끌면 옮기기");
const search = ({ page }: EditorPage) => page.getByRole("combobox", { name: "넣을 블록 찾기" });
/** Presses [+] beside the line of this number. */
async function add(editor: EditorPage, number: number) {
  const line = editor.page.locator(".cm-line").nth(number - 1);
  await line.hover();
  await expect(plus(editor)).toBeVisible();
  const at = await line.boundingBox();
  await expect
    .poll(async () => Math.abs(((await plus(editor).boundingBox())?.y ?? 0) - (at?.y ?? 0)))
    .toBeLessThan((at?.height ?? 0) + 4);
  await plus(editor).click();
}

test("[+] puts the block that is searched for under its block, in one step", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("", { views: true });
  const note = "- 가⏎  - 안⏎- 나¦⏎⏎끝⏎";
  await put(editor, note);
  await call(editor, "transactions");
  await add(editor, 1);
  await expect(search(editor)).toBeFocused();
  // The item with all that is under it.
  const [under, field] = [await page.locator(".cm-line").nth(1).boundingBox(), await search(editor).boundingBox()];
  expect((field?.y ?? 0) - (under?.y ?? 0) - (under?.height ?? 0)).toBeLessThan(16);
  await ime.type("하", { finish: false });
  await expect(chosen(editor)).toHaveText("할 일");
  await ime.shrink([""]);
  await ime.type("글머", { finish: false });
  await ime.enter("passes");
  await expect(search(editor)).toHaveValue("글머");
  expect(await marked(editor)).toBe(note);
  await page.keyboard.press("Enter");
  expect(await marked(editor)).toBe("- 가⏎  - 안⏎- ¦⏎- 나⏎⏎끝⏎");
  await expect(content(editor)).toBeFocused();
  await ime.type("새");
  expect(inLine(await call(editor, "undoOnce"))).toBe("- 가⏎  - 안⏎- ⏎- 나⏎⏎끝⏎");
  expect(await call(editor, "undoOnce")).toBe(lines(note).replace("¦", ""));
  expect((await editor.read()).failed).toBe(0);
});

test("a free blank line has a [+] and no handle, and one in a list belongs to the item above", async ({ editor }) => {
  await editor.open("", { views: true });
  await put(editor, "가¦⏎⏎⏎⏎- 나⏎⏎- 다⏎");
  await add(editor, 3);
  await expect(grip(editor)).toBeHidden();
  await list(editor).getByRole("option", { name: "제목 1단계" }).click();
  expect(await marked(editor)).toBe("가⏎⏎# ¦⏎⏎- 나⏎⏎- 다⏎");
  const item = editor.page.locator(".cm-line").nth(5);
  await item.hover();
  await expect(grip(editor)).toBeVisible();
  await add(editor, 6);
  await list(editor).getByRole("option", { name: "글머리표" }).click();
  expect(await marked(editor)).toBe("가⏎⏎# ⏎⏎- 나⏎- ¦⏎⏎- 다⏎");
});

test("Esc and a press elsewhere close the list of [+], and the cursor is where it was", async ({ editor }) => {
  const { page } = editor;
  await editor.open("", { views: true });
  const note = "하나⏎⏎둘 셋¦⏎⏎넷⏎";
  await put(editor, note);
  await call(editor, "transactions");
  for (const close of [
    () => page.keyboard.press("Escape"),
    () => page.locator(".cm-line", { hasText: "하나" }).click(),
    () => page.mouse.click(5, 500),
    // Beside the buttons of the views, where nothing takes the focus.
    () => page.mouse.click(1200, 10),
  ]) {
    await add(editor, 5);
    await expect(search(editor)).toBeFocused();
    await close();
    await expect(list(editor)).toHaveCount(0);
    await expect(content(editor)).toBeFocused();
    expect(await marked(editor)).toBe(note);
  }
  await editor.ime.type("글", { finish: false });
  expect(await editor.read()).toMatchObject({ starts: 1, ends: 0 });
  await add(editor, 5);
  await expect(search(editor)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(content(editor)).toBeFocused();
  expect(await marked(editor)).toBe(note.replace("¦", "글¦"));
  expect(await editor.read()).toMatchObject({ starts: 1, ends: 1, failed: 0 });
  await put(editor, note);
  // The earlier save can have the same bytes while the edit undoing 글 is still dirty.
  const saved = lines(note).replace("¦", "");
  await expect.poll(() => call(editor, "read")).toMatchObject({ state: "Clean", saved });
  await add(editor, 5);
  const outside = `${saved}\n밖에서 온 글\n`;
  await editor.outside(outside);
  await expect.poll(() => call(editor, "read")).toMatchObject({ state: "Clean", text: outside });
  await expect(list(editor)).toHaveCount(0);
  await expect(content(editor)).toBeFocused();
});

test("where no block can stand [+] says why", async ({ editor }) => {
  await editor.open("", { views: true });
  await put(editor, "¦글⏎⏎```⏎코드⏎");
  await add(editor, 4);
  await expect(editor.page.getByRole("status").filter({ hasText: "닫히지 않은 코드 블록이 있어" })).toHaveCount(1);
  await expect(list(editor)).toHaveCount(0);
});

test("at 150% [+] stands left of the handle, and nothing is there in a note that is only read", async ({ editor }) => {
  const note = "하나⏎⏎둘⏎";
  await editor.open(lines(note), { zoom: 1.5 });
  const line = editor.page.locator(".cm-line").first();
  await line.hover();
  await expect(plus(editor)).toBeVisible();
  const [text, left, right] = [
    await line.boundingBox(),
    await plus(editor).boundingBox(),
    await grip(editor).boundingBox(),
  ];
  expect((left?.x ?? 0) + (left?.width ?? 0)).toBeLessThanOrEqual((right?.x ?? 0) + 0.5);
  expect((right?.x ?? 0) + (right?.width ?? 0)).toBeLessThanOrEqual(text?.x ?? 0);
  expect(left?.x).toBeGreaterThanOrEqual(0);
  expect(Math.abs((left?.y ?? 0) - (right?.y ?? 0))).toBeLessThan(1);

  await editor.open(lines(note), { readOnly: true });
  await line.hover();
  await settled(editor);
  await expect(plus(editor)).toBeHidden();
  await line.click();
  await editor.page.keyboard.type("/");
  await expect(list(editor)).toHaveCount(0);
  expect((await editor.read()).text).toBe(lines(note));
});
