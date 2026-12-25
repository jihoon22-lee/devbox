import { call, type EditorPage, expect, test } from "./editor-page";

const table = "| 가 | 나 |\n| --- | --- |\n| 다 | 라 |\n| 마 | 바 |";
const note = "위\n\n" + table + "\n\n아래";
const cell = (e: EditorPage, name: string) => e.page.getByRole("textbox", { name, exact: true });
const focused = (e: EditorPage, name: string) => expect(cell(e, name)).toBeFocused();

test("composition survives two outside rewrites, including pane closure", async ({ editor: e }) => {
  for (const close of [false, true]) {
    const before = note.replace("다 | 라", "그린 | 라");
    await e.open(before);
    await cell(e, "1행 1열").focus();
    await press(e, "End Space");
    await e.ime.type("그", { finish: false });
    await call(e, "rewrite", [["위", "윗글"]]);
    await call(e, "rewrite", [
      ["그린 그", "그!"],
      ["아래", "아랫글"],
    ]);
    await e.ime.compose("긍");
    const wanted = before.replace("위", "윗글").replace("그린", "긍!").replace("아래", "아랫글");
    await expect.poll(async () => (await call(e, "read")).stored).toBe(wanted);
    if (close) await call(e, "closePane");
    else await e.ime.commit();
    await expect.poll(async () => (await call(e, "read")).saved).toBe(wanted);
    const result = await call(e, "read");
    expect(result.stored).toBe(wanted);
    if (!close) expect(result.text).toBe(wanted);
    expect(result.starts).toBe(result.ends);
  }
});

test("a tab already in a cell and Unicode spaces survive uninterrupted composition", async ({ editor: e }) => {
  const original = note.replace("다 | 라", "　a\tb\u00a0 | 라");
  await e.open(original);
  const box = cell(e, "1행 1열");
  await box.focus();
  await press(e, "End");
  await e.ime.type("한글", { finish: false });
  const open = await e.read();
  expect(open.starts).toBe(open.ends + 1);
  await e.ime.commit();
  expect((await e.read()).text).toBe(original.replace("b\u00a0", "b\u00a0한글"));
  expect((await e.read()).ends).toBe(open.starts);
});

test("a caret after an escaped pipe survives two source trips, search and the menu", async ({ editor: e }) => {
  const original = note.replace("라", "왼\\|오른");
  await e.open(original, { views: true });
  const choose = (name: string) => e.page.getByRole("button", { name, exact: true }).click();
  await cell(e, "1행 2열").focus();
  await press(e, "End ArrowLeft ArrowLeft");
  for (let i = 0; i < 2; i++) {
    await choose("원문");
    await expect.poll(() => call(e, "marked")).toBe(original.replace("오른", "¦오른"));
    await choose("편집");
    await focused(e, "1행 2열");
  }
  await press(e, "Control+f");
  await expect(e.page.locator(".cm-search input").first()).toBeFocused();
  await press(e, "Escape");
  await focused(e, "1행 2열");
  await press(e, "Shift+F10");
  await expect(e.page.getByRole("menu", { name: "표 메뉴" })).toBeVisible();
  await press(e, "Escape");
  await focused(e, "1행 2열");
  await press(e, "x");
  expect((await e.read()).text).toBe(original.replace("오른", "x오른"));
});

test("outside insertion before offset zero keeps block shortcuts on the table", async ({ editor: e }) => {
  for (const key of ["Control+Shift+KeyK", "Alt+ArrowUp"]) {
    await e.open(table);
    await cell(e, "1행 2열").focus();
    await call(e, "rewrite", [["| 가", "앞\n\n| 가"]]);
    await expect.poll(() => call(e, "marked")).toBe("앞\n\n¦" + table);
    await press(e, key);
    expect((await e.read()).text).toBe(key.startsWith("Alt") ? table + "\n\n앞" : "앞");
    await press(e, "Control+z");
    await focused(e, "1행 2열");
    expect((await e.read()).text).toBe("앞\n\n" + table);
  }
});

test("history beforeinput returns to the edited column despite the two new pipes", async ({ editor: e }) => {
  const original = table.replace("| 다 | 라 |", "다 | 라");
  for (const redo of [false, true]) {
    await e.open(original);
    await cell(e, "1행 1열").focus();
    await press(e, "End x");
    const history = async (inputType: string) => {
      const other = cell(e, "2행 2열");
      await other.focus();
      expect(
        await other.evaluate(
          (box, inputType) =>
            box.dispatchEvent(new InputEvent("beforeinput", { bubbles: true, cancelable: true, inputType })),
          inputType,
        ),
      ).toBe(false);
      await focused(e, "1행 1열");
    };
    await history("historyUndo");
    if (redo) await history("historyRedo");
    await press(e, "z");
    expect((await e.read()).text).toBe(table.replace("다", redo ? "다xz" : "다z"));
  }
});

test("after visiting two tables only the held cell stays tabbable while locked", async ({ editor: e }) => {
  await e.open(table + "\n\n" + table);
  const pair = cell(e, "1행 2열");
  await pair.first().focus();
  await pair.last().focus();
  await call(e, "lock", true);
  await expect(e.page.locator('table [tabindex="0"]')).toHaveCount(1);
  await expect(pair.last()).toHaveAttribute("tabindex", "0");
});

test("table menu edits are one undo and keep focus in the grid", async ({ editor: e }) => {
  await e.open(note, { views: true });
  test.slow();
  const menu = e.page.getByRole("menu", { name: "표 메뉴" });
  for (const [label, rows, goal] of [
    ["위에 행 추가", "| 가 | 나 |\n| --- | --- |\n|  |  |\n| 다 | 라 |\n| 마 | 바 |", "1행 1열"],
    ["아래에 행 추가", "| 가 | 나 |\n| --- | --- |\n| 다 | 라 |\n|  |  |\n| 마 | 바 |", "2행 1열"],
    ["왼쪽에 열 추가", "| 가 |  | 나 |\n| --- |---| --- |\n| 다 |  | 라 |\n| 마 |  | 바 |", "1행 2열"],
    ["오른쪽에 열 추가", "| 가 | 나 |  |\n| --- | --- |---|\n| 다 | 라 |  |\n| 마 | 바 |  |", "1행 3열"],
    ["행 삭제", "| 가 | 나 |\n| --- | --- |\n| 마 | 바 |", "1행 2열"],
    ["열 삭제", "| 가 |\n| --- |\n| 다 |\n| 마 |", "1행 1열"],
  ] as const) {
    await cell(e, "1행 2열").focus();
    await press(e, "Shift+F10");
    await menu.getByRole("menuitem", { name: label, exact: true }).click();
    await focused(e, goal);
    await expect.poll(async () => (await e.read()).text).toBe(note.replace(table, rows));
    await press(e, "Control+z");
    expect((await e.read()).text).toBe(note);
    await focused(e, "1행 2열");
  }
});
test("menu key and button return to the same cell, and locked tables have neither", async ({ editor: e }) => {
  await e.open(note, { views: true });
  const menu = e.page.getByRole("menu", { name: "표 메뉴" });
  const button = e.page.getByRole("button", { name: "표 메뉴" });
  await cell(e, "1행 2열").focus();
  for (const open of [() => press(e, "ContextMenu"), () => button.click()]) {
    await open();
    await expect(menu).toBeVisible();
    await press(e, "Escape");
    await focused(e, "1행 2열");
  }
  expect((await e.read()).text).toBe(note);
  await call(e, "lock", true);
  await expect(button).toHaveCount(0);
  await press(e, "Shift+F10");
  await expect(menu).toHaveCount(0);
});
test("last Tab adds a row and can be undone and redone", async ({ editor: e }) => {
  await e.open(note);
  await cell(e, "2행 2열").focus();
  await press(e, "Tab");
  await focused(e, "3행 1열");
  const after = note.replace(table, table + "\n|  |  |");
  expect((await e.read()).text).toBe(after);
  await press(e, "Control+z");
  expect((await e.read()).text).toBe(note);
  await expect(e.page.locator("table [role=textbox]:focus")).toHaveCount(1);
  await press(e, "Control+y");
  expect((await e.read()).text).toBe(after);
  await expect(e.page.locator("table [role=textbox]:focus")).toHaveCount(1);
});
test("the 201st row opens as source with the reason and the cursor", async ({ editor: e }) => {
  const full = "| 가 | 나 |\n|---|---|" + "\n| 1 | 2 |".repeat(200);
  await e.open(full, { views: true });
  await cell(e, "200행 2열").focus();
  await press(e, "Tab");
  const reason = "표가 커서 원문으로 보입니다(200행, 2,000칸까지).";
  await expect(e.page.getByRole("status").filter({ hasText: reason })).toBeVisible();
  expect(await call(e, "marked")).toBe(full + "\n| ¦ |  |");
  await expect(e.page.locator(".cm-content")).toBeFocused();
  // The reason is above the virtualized part of the source.
  await press(e, "Control+Home");
  await expect(e.page.locator(".cm-note-reason")).toHaveText(reason);
});

async function press(e: EditorPage, keys: string) {
  for (const key of keys.split(" ")) await e.page.keyboard.press(key);
}
test("enter and leave at every edge without writing", async ({ editor: e }) => {
  await e.open(note);
  for (const [from, key, box, exit] of [
    ["위\n¦\n", "ArrowDown", "머리글 1열", "ArrowUp"],
    ["위\n¦\n", "ArrowRight", "머리글 1열", "ArrowLeft"],
    ["위\n¦\n", "ArrowDown", "머리글 1열", "Shift+Tab"],
    ["\n¦\n아래", "ArrowUp", "2행 1열", "ArrowDown"],
    ["\n¦\n아래", "ArrowLeft", "2행 2열", "ArrowRight"],
  ] as const) {
    const marked = note.replace(from.replace("¦", ""), from);
    if ((await call(e, "marked")) !== marked) await call(e, "put", marked);
    await press(e, key);
    await focused(e, box);
    await press(e, exit);
    expect(await call(e, "marked")).toBe(marked);
  }
  await e.open(table);
  await cell(e, "머리글 1열").focus();
  await press(e, "Home ArrowUp ArrowLeft Shift+Tab");
  await focused(e, "머리글 1열");
  await cell(e, "2행 2열").focus();
  await press(e, "End ArrowDown ArrowRight");
  await focused(e, "2행 2열");
  await press(e, "Escape");
  expect(await call(e, "marked")).toBe("¦" + table);
  await e.open("위\n\n" + table);
  await cell(e, "2행 2열").focus();
  await press(e, "Escape");
  expect(await call(e, "marked")).toBe("위\n¦\n" + table);
  await press(e, "ArrowDown");
  await cell(e, "2행 2열").focus();
  await press(e, "Enter");
  expect(await call(e, "marked")).toBe("위\n\n" + table + "\n¦");
  await press(e, "a");
  await expect.poll(async () => (await e.read()).text).toBe("위\n\n" + table + "\n\na");
  await e.open(table + "\n\n끝");
  await cell(e, "2행 2열").focus();
  await press(e, "Enter");
  expect(await call(e, "marked")).toBe(table + "\n¦\n끝");
});

test("Ctrl+A selects one cell then the whole source, vertical arrows cross wrapped lines first", async ({
  editor: e,
}) => {
  const text = "가나다라 ".repeat(60).trim();
  const long = note.replace("다", text);
  await e.open(long);
  await cell(e, "1행 1열").focus();
  const offset = () =>
    cell(e, "1행 1열").evaluate((box) => {
      const sel = document.getSelection()!;
      return box.contains(sel.focusNode) ? sel.focusOffset : -1;
    });
  await press(e, "Control+Home");
  expect(await offset()).toBe(0);
  await press(e, "ArrowDown");
  await focused(e, "1행 1열");
  expect(await offset()).toBeGreaterThan(0);
  await press(e, "Control+End");
  expect(await offset()).toBe(text.length);
  await press(e, "ArrowUp");
  await focused(e, "1행 1열");
  expect(await offset()).toBeLessThan(text.length);
  await press(e, "Control+a");
  expect(await e.page.evaluate(() => getSelection()?.toString())).toBe(text);
  await press(e, "Control+a");
  expect(await call(e, "marked")).toBe("¦" + long + "¦");
});

test("one syllable at the beginning, in empty and filled cells and the three Enter orders", async ({ editor: e }) => {
  await e.open(note);
  for (const order of ["swallowed", "passes", "after"] as const) {
    await call(e, "put", "¦위\n\n가 | 나\n-- | --\n| | 라 |\n| 마 | 바 |");
    await cell(e, "머리글 1열").focus();
    await press(e, "Home");
    await e.ime.type("한", { finish: false });
    await e.ime.enter(order);
    if (order === "swallowed") await press(e, "Enter");
    await focused(e, "1행 1열");
    await e.ime.type("글", { finish: false });
    await e.ime.arrow("ArrowDown");
    await focused(e, "2행 1열");
    await press(e, "End");
    await e.ime.type("끝");
    await press(e, "Escape");
    const read = await e.read();
    expect(read.text).toBe("위\n\n| 한가 | 나 |\n-- | --\n| 글 | 라 |\n| 마끝 | 바 |");
    expect(read.starts).toBe(read.ends);
    expect(read.failed).toBe(0);
  }
});
test("the Tab that ends composition cannot write the last syllable twice, even when the pane closes", async ({
  editor: e,
}) => {
  await e.open(note);
  await cell(e, "1행 1열").focus();
  await press(e, "End");
  await e.ime.type("값", { finish: false });
  await cell(e, "1행 1열").evaluate((box) =>
    box.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", code: "Tab", keyCode: 229, bubbles: true })),
  );
  await e.ime.commit();
  await press(e, "Tab");
  await focused(e, "1행 1열");
  await press(e, "Tab");
  await focused(e, "1행 2열");
  await e.ime.type("둘", { finish: false });
  await call(e, "closePane");
  const read = await call(e, "read");
  expect(read.stored).toBe(note.replace("다 | 라", "다값 | 둘라"));
  expect(read.starts).toBe(read.ends);
});
test("edits near the table keep the same grid and move the caret with the letter", async ({ editor: e }) => {
  test.slow();
  await e.open(note);
  for (const [old, put] of [
    ["위", "윗글"],
    ["아래", "아랫글"],
    ["위\n\n", "위\n\n앞\n\n"],
    ["\n\n아래", "\n\n뒤\n\n아래"],
    ["가", "머리"],
    ["다", "하나"],
    ["마", "끝"],
    ["나", "두번째"],
    ["라", "라새"],
    ["| 다", "| 새 | 줄 |\n| 다"],
    ["| 마 | 바 |\n", ""],
    ["위\n\n", ""],
    [
      table,
      table
        .split("\n")
        .map((line, i) => (i === 1 ? "| --- " : "| 새 ") + line)
        .join("\n"),
    ],
  ] as const) {
    await call(e, "put", "¦" + note);
    const box = cell(e, "1행 2열");
    await box.focus();
    await press(e, "End");
    const grid = await e.page.locator(".cm-note-grid").elementHandle();
    await call(e, "rewrite", [[old, put]]);
    const next = note.replace(old, put);
    await expect.poll(async () => (await e.read()).text).toBe(next);
    expect(await grid?.evaluate((el) => el.isConnected)).toBe(true);
    await press(e, "x");
    const where = put === "라새" ? put : "라";
    expect((await e.read()).text).toBe(next.replace(where, where + "x"));
  }
});
test("when a row or the table disappears, the next key still reaches the note", async ({ editor: e }) => {
  for (const [old, put] of [
    ["| 다 | 라 |\n", ""],
    ["| --- | --- |\n", ""],
    [table, "다른 글"],
    ["| 마 | 바 |", "| 마 | 바 |\n".repeat(201)],
  ] as const) {
    await e.open(note);
    await cell(e, "1행 2열").focus();
    await press(e, "End");
    await call(e, "rewrite", [[old, put]]);
    await expect.poll(async () => (await e.read()).text).toBe(note.replace(old, put));
    await press(e, "x");
    const read = await e.read();
    expect(read.text.match(/x/g)).toHaveLength(1);
    expect(read.failed).toBe(0);
  }
});
test("deletions at both ends enter the table without joining surrounding text", async ({ editor: e }) => {
  await e.open(note);
  for (const [pos, key] of [
    [2, "Delete"],
    [2, "Control+Delete"],
    [2, "Control+Shift+Delete"],
    [4 + table.length, "Backspace"],
    [4 + table.length, "Control+Backspace"],
    [4 + table.length, "Control+Shift+Backspace"],
    [5 + table.length, "Backspace"],
  ] as const) {
    await call(e, "put", note.slice(0, pos) + "¦" + note.slice(pos));
    // The first press only enters. Later presses can delete the letter in the focused cell.
    const cleared = note.replace(pos === 2 ? "가" : "바", "");
    for (let i = 0; i < 4; i++) {
      await press(e, key);
      const actual = (await e.read()).text;
      if (!i) expect(actual).toBe(note);
      else expect([note, cleared]).toContain(actual);
    }
  }
});

test("saving, finding, moving a block, switching notes and undo across text and cell", async ({ editor: e }) => {
  await e.open(note);
  await call(e, "put", "위¦" + note.slice(1));
  await press(e, "x Control+s");
  await expect.poll(async () => (await e.read()).saved).toBe("위x" + note.slice(1));
  await cell(e, "1행 2열").focus();
  const saves = await call(e, "saves");
  await press(e, "End y Control+s");
  const after = "위x" + note.slice(1).replace("라", "라y");
  await expect.poll(async () => (await e.read()).saved).toBe(after);
  expect(await call(e, "saves")).toBe(saves + 1);
  await press(e, "Control+z");
  await focused(e, "1행 2열");
  await press(e, "Control+z");
  expect((await e.read()).text).toBe(note);
  await expect(e.page.locator(".cm-content")).toBeFocused();
  await press(e, "Control+y");
  expect((await e.read()).text).toBe("위x" + note.slice(1));
  await press(e, "Control+Shift+KeyZ");
  expect((await e.read()).text).toBe(after);
  await cell(e, "1행 2열").focus();
  await press(e, "Control+f");
  await expect(e.page.locator(".cm-search input").first()).toBeFocused();
  await press(e, "Escape");
  await focused(e, "1행 2열");
  await press(e, "Alt+ArrowUp");
  await focused(e, "1행 2열");
  expect((await e.read()).text.startsWith("| 가")).toBe(true);
  await call(e, "showOther");
  await call(e, "showNote");
  await call(e, "focus");
  await focused(e, "1행 2열");
  await press(e, "End z");
  expect((await e.read()).text).toContain("라yz");
});

test("the source and reading views return to the cell, and /표 opens its first cell", async ({ editor: e }) => {
  const choose = (name: string) => e.page.getByRole("button", { name, exact: true }).click();
  await e.open(note, { views: true });
  for (const mode of ["원문", "읽기"]) {
    await cell(e, "1행 2열").focus();
    await press(e, "End");
    await choose(mode);
    if (mode === "원문") await expect.poll(() => call(e, "marked")).toBe(note.replace("라", "라¦"));
    else await expect(e.page.getByRole("region", { name: "읽기" })).toBeVisible();
    await choose("편집");
    await focused(e, "1행 2열");
    expect((await e.read()).text).toBe(note);
  }
  await call(e, "put", "¦");
  await press(e, "/");
  await e.ime.type("표");
  await press(e, "Enter x");
  expect((await e.read()).text).toBe("| x |  |\n|---|---|\n|  |  |");
});

test("a lock keeps the cell and a completed image goes below the table", async ({ editor: e }) => {
  await e.open(note);
  const box = cell(e, "1행 2열");
  await box.focus();
  await press(e, "End");
  const node = await box.elementHandle();
  await call(e, "lock", true);
  await expect(box).toHaveAttribute("contenteditable", "false");
  await expect(box).toHaveAttribute("tabindex", "0");
  await expect(e.page.locator("table [tabindex='0']")).toHaveCount(1);
  await call(e, "lock", false);
  await expect(box).toHaveAttribute("contenteditable", "plaintext-only");
  expect(await node?.evaluate((el) => el.isConnected)).toBe(true);
  await focused(e, "1행 2열");
  await call(e, "upload");
  await press(e, "x");
  expect((await e.read()).text).toContain("라x");
  expect((await e.read()).text).toContain("바 |\n\n![test](test.png)");
});

test("paste plain text, escape pipes and discard only uncommitted edge blanks", async ({ editor: e }) => {
  await e.open(note);
  const box = cell(e, "1행 1열");
  await box.focus();
  await press(e, "Control+a");
  await box.evaluate((el) => {
    const data = new DataTransfer();
    data.setData("text/plain", "위\n아래\t|");
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await press(e, "Space");
  await expect(box).toHaveText("위 아래 |");
  expect((await e.read()).text).toBe(note.replace("다", "위 아래 \\|"));
  await press(e, "x Space Tab");
  expect(await box.textContent()).toBe("위 아래 | x");
  expect((await e.read()).text).toBe(note.replace("다", "위 아래 \\| x"));
});

for (const zoom of [1, 1.5]) {
  test("grid commands and the margin at " + zoom, async ({ editor: e }) => {
    test.slow();
    const { page } = e;
    await e.open(table, { zoom });
    await call(e, "transactions");
    const bounds = (await page.locator(".cm-note-grid").boundingBox())!;
    await page.mouse.click(bounds.x + bounds.width / 2, bounds.y + bounds.height + 4);
    await focused(e, "2행 1열");
    for (const chord of ["Control+g", "Control+Shift+KeyG", "F3", "Shift+F3"]) {
      await press(e, chord);
      await expect(page.locator(".cm-search input").first()).toBeFocused();
      await press(e, "Escape");
      await focused(e, "2행 1열");
    }
    expect(await call(e, "writes")).toBe(0);
    await e.open(note, { zoom });
    await cell(e, "1행 2열").focus();
    await press(e, "Alt+ArrowDown");
    expect((await e.read()).text).toBe("위\n\n아래\n\n" + table);
    await focused(e, "1행 2열");
    for (const direction of ["Down", "Up"]) {
      await press(e, "Alt+Shift+Arrow" + direction);
      expect((await e.read()).text).toBe("위\n\n아래\n\n" + table + "\n\n" + table);
      await expect(page.locator("table [role=textbox]:focus")).toHaveCount(1);
      await press(e, "Control+z");
      await focused(e, "1행 2열");
    }
    await press(e, "Control+Shift+KeyK");
    expect((await e.read()).text).toBe("위\n\n아래");
    await press(e, "Control+z");
    await focused(e, "1행 2열");
    await e.open("바탕", { views: true, zoom });
    await page.locator(".cm-line", { hasText: "바탕" }).hover();
    await page.getByTitle("블록 넣기").click();
    await page.getByRole("combobox", { name: "넣을 블록 찾기" }).fill("표");
    await page.getByRole("option", { name: "표", exact: true }).click();
    await focused(e, "머리글 1열");
    await press(e, "a");
    expect((await e.read()).text).toContain("| a |  |");
  });
  test(`표의 칸을 지나고 한글을 쓴다 ${zoom}`, async ({ editor: e }) => {
    await e.open(note, { zoom });
    await call(e, "transactions");
    const key = (key: string) => e.page.keyboard.press(key);
    await expect(cell(e, "머리글 2열")).toHaveText("나");
    await cell(e, "1행 1열").focus();
    await key("Tab");
    await focused(e, "1행 2열");
    await key("Shift+Tab");
    await key("End");
    await key("ArrowRight");
    await focused(e, "1행 2열");
    await key("ArrowLeft");
    await focused(e, "1행 1열");
    expect((await e.read()).text).toBe(note);
    expect(await call(e, "writes")).toBe(0);
    await e.ime.type("한글");
    expect((await e.read()).text).toBe(note.replace("다", "다한글"));
    expect(await e.undoAll()).toBe(note);
  });
}
