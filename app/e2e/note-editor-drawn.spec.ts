import { call, expect, test } from "./editor-page";

const picture = "![글](pic.png)";
const diagram = "~~~mermaid\ngraph TD; A[글]-->B\n~~~";
const database = '~~~devbox-db\n{"id":"ops"}\n~~~';

test("the first syllable goes in front of a drawn block", async ({ editor }) => {
  for (const [text, selector] of [
    [picture, ".cm-note-picture img"],
    [diagram, ".cm-note-diagram svg"],
    [database, ".cm-note-database"],
  ] as const) {
    await editor.open(text);
    await expect(editor.page.locator(selector)).toBeVisible({ timeout: 15000 });
    await call(editor, "focus");
    await editor.ime.type("한글");
    expect.soft(await editor.read(), text).toMatchObject({ text: "한글\n\n" + text, starts: 2, ends: 2, failed: 0 });
    expect.soft(await call(editor, "undoOnce")).toBe(text);
  }
});

test("pictures and diagrams open on click and keep a syllable while redrawing", async ({ editor }) => {
  const { page, ime } = editor;
  const text = "위\n" + picture + "\n아래\n\n" + diagram + "\n\n끝";
  await editor.open(text);
  const image = page.locator(".cm-note-picture img");
  const drawing = page.locator(".cm-note-diagram");
  await image.click();
  expect(await call(editor, "marked")).toBe(text.replace(picture, picture + "¦"));
  await page.keyboard.press("Home");
  for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowRight");
  await ime.type("사진");
  const edited = text.replace("![글", "![글사진");
  expect(await editor.read()).toMatchObject({ text: edited, starts: 2, ends: 2 });
  await expect(image).toBeVisible();
  await expect(drawing.locator("svg")).toBeVisible({ timeout: 15000 });
  await drawing.click();
  expect(await call(editor, "marked")).toBe(edited.replace("graph", "¦graph"));
  await page.keyboard.press("End");
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowLeft");
  await ime.type("다음", {
    finish: false,
    onStep: async () => {
      const { starts, ends } = await editor.read();
      expect(starts - ends).toBe(1);
    },
  });
  await expect(drawing.locator("svg")).toContainText("글다음");
  await ime.commit();
  expect(await editor.read()).toMatchObject({ starts: 4, ends: 4, failed: 0 });
  await page.keyboard.press("Delete");
  await expect(drawing.locator(".cm-note-reason")).toHaveText("다이어그램을 그리지 못했습니다. 문법을 확인해 주세요.");
  await expect(drawing.locator("svg")).toContainText("글다음");
});

test("the arrow keys enter and leave a picture, its handle moves it as a block", async ({ editor }) => {
  const { page } = editor;
  await editor.open("");
  for (const [key, before, after] of [
    ["ArrowDown", "위¦\n" + picture + "\n아래", "위\n¦" + picture + "\n아래"],
    ["ArrowUp", "위\n" + picture + "\n¦아래", "위\n¦" + picture + "\n아래"],
    ["ArrowRight", "위¦\n" + picture + "\n아래", "위\n¦" + picture + "\n아래"],
    ["ArrowLeft", "위\n" + picture + "\n¦아래", "위\n" + picture + "¦\n아래"],
  ] as const) {
    await call(editor, "put", before);
    await page.keyboard.press(key);
    expect.soft(await call(editor, "marked"), key).toBe(after);
    await page.keyboard.press("Control+End");
    await expect(page.locator(".cm-note-picture img")).toBeVisible();
  }
  const text = "위\n\n" + picture + "\n\n아래";
  await call(editor, "put", text + "¦");
  await page.locator(".cm-note-picture img").hover();
  await page.getByTitle("누르면 블록 메뉴, 끌면 옮기기").hover();
  await page.mouse.down();
  const top = await page.locator(".cm-line", { hasText: "위" }).boundingBox();
  await page.mouse.move(top!.x + 20, top!.y + 3, { steps: 6 });
  await expect(page.locator(".cm-note-drop")).toBeVisible();
  await page.mouse.up();
  expect((await editor.read()).text).toBe(picture + "\n\n위\n\n아래");
  expect(await call(editor, "undoOnce")).toBe(text);
});

test("code is copied without fences and their indentation, also when locked", async ({ editor }) => {
  const { page } = editor;
  const text = "위\n\n  ~~~js\n  let a\n    b\n c\n  ~~~\n";
  await editor.open(text, { readOnly: true });
  await page.getByText("let a").first().hover();
  const copy = page.locator(".cm-note-copy");
  await expect(copy).toHaveAttribute("tabindex", "-1");
  await copy.click();
  expect(await call(editor, "copied")).toBe("let a\n  b\nc");
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await editor.open("위\n\n" + diagram, { views: true });
  await page.locator(".cm-note-diagram").click();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "코드 복사" }).click();
  await expect(page.getByText("코드를 복사했습니다")).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("graph TD; A[글]-->B");
});

test("seven headings keep their eight pixel offset with known pictures", async ({ editor }) => {
  const { page } = editor;
  const section = "\n\n" + picture + "\n\n" + "본문\n\n".repeat(22);
  const headings = Array.from({ length: 7 }, (_, i) => "제목 " + i);
  const text = "위" + section + headings.map((name) => "# " + name + section.replace("![글]", `![${name}]`)).join("");
  await editor.open(text, {
    views: true,
    outline: true,
  });
  await expect(page.locator(".cm-note-picture img").first()).toHaveJSProperty("naturalHeight", 120);
  for (const name of [6, 2, 4, 0, 5, 1, 3].map((i) => headings[i]!)) {
    await page.getByRole("button", { name, exact: true }).click();
    const heading = page.locator(".cm-note-h1", { hasText: name });
    await expect(heading).toBeVisible();
    // CodeMirror scrolls the character at the target. The heading's padding starts above it.
    const top = await heading.evaluate(async (el) => {
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      return el.closest(".cm-scroller")!.getBoundingClientRect().top;
    });
    const offset = (await call(editor, "letter", text.indexOf("# " + name))).top - top;
    expect.soft(Math.abs(offset - 8), name + " at " + offset).toBeLessThanOrEqual(1);
  }
});

test("identical diagrams keep their own labels and arrows after the first is folded", async ({ editor }) => {
  const { page } = editor;
  const source = "\n~~~mermaid\ngraph TD\naccTitle: 순서\nA[가]-->B[나]\n~~~\n";
  await editor.open("# 첫째" + source + "# 둘째" + source);
  const copies = page.locator(".cm-note-diagram svg");
  await expect(copies).toHaveCount(2, { timeout: 15000 });
  const check = async () => {
    for (const svg of await copies.all()) {
      await expect(svg).toHaveAccessibleName("순서");
      await expect(svg).toBeVisible();
      expect(
        await svg.evaluate((el) => {
          const root = el.getRootNode() as Document | ShadowRoot;
          const edge = el.querySelector("[marker-end]")!;
          const id = edge.getAttribute("marker-end")!.match(/#([^)]+)/)?.[1];
          return (
            !!id &&
            el.contains(root.getElementById(id)) &&
            getComputedStyle(edge).markerEnd !== "none" &&
            getComputedStyle(el).maxWidth !== "none"
          );
        }),
      ).toBe(true);
    }
  };
  await check();
  const first = page.locator(".cm-note-h1").first();
  await first.hover();
  await first.locator(".cm-note-fold").click();
  await expect(copies).toHaveCount(1);
  await check();
});
