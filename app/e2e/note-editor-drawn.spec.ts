import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { decodeFrame } from "../src/rpc/frame";
import type { RowGroup } from "../src/rpc/gen/rpc";
import { call, expect, test } from "./editor-page";
import { Ime } from "./ime";
import { test as withDaemon } from "./support";
import { at } from "./themes";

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

test("a database stays drawn, takes focus from every side and hands keys back", async ({ editor: e }) => {
  const { page } = e;
  const original = "위\n" + database + "\n아래";
  await e.open(original, { views: true });
  const box = page.locator(".cm-note-database");
  const grid = box.getByRole("grid");
  const cell = grid.locator('[role="gridcell"][aria-selected="true"]');
  const content = page.locator(".cm-content");
  await expect(grid).toHaveAttribute("aria-rowcount", "201");
  expect(await box.evaluate((node) => [node.tabIndex, getComputedStyle(node).display])).toEqual([-1, "flow-root"]);
  await call(e, "focus");
  await page.keyboard.press("x");
  await page.keyboard.press("ArrowDown");
  await expect(cell).toBeFocused();
  const { before, steps } = await call(e, "databaseHistory");
  expect(before.undo).toBeGreaterThan(0);
  for (const step of steps) expect(step).toEqual({ cancelled: true, after: before });
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+z");
  expect((await e.read()).text).toBe(original);
  for (const [key, above] of [
    ["ArrowDown", true],
    ["ArrowRight", true],
    ["ArrowUp", false],
    ["ArrowLeft", false],
  ] as const) {
    await call(e, "put", above ? "위¦\n" + database + "\n아래" : "위\n" + database + "\n¦아래");
    await page.keyboard.press(key);
    await expect(cell).toBeFocused();
    expect(await call(e, "marked")).toBe("위\n¦" + database + "\n아래");
    await page.keyboard.press("Escape");
    await expect(content).toBeFocused();
    expect(await call(e, "marked")).toBe("위\n" + database + "\n¦아래");
  }
  await box.getByRole("tab", { name: "전체" }).focus();
  await page.keyboard.press("Shift+Tab");
  expect(await call(e, "marked")).toBe("위¦\n" + database + "\n아래");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Tab");
  expect(await call(e, "marked")).toBe("위\n" + database + "\n¦아래");
  await page.keyboard.press("Backspace");
  await expect(cell).toBeFocused();
  expect((await e.read()).text).toBe(original);
  for (const chord of ["Control+g", "F3", "Control+f"]) {
    await page.keyboard.press(chord);
    await expect(page.locator(".cm-search input").first()).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(cell).toBeFocused();
  }
  await page.keyboard.press("ArrowDown");
  await expect(cell).toHaveText("노트 1");
  const chosen = await cell.elementHandle();
  await page.keyboard.press("Shift+Alt+ArrowDown");
  expect((await e.read()).text).toBe(original);
  await page.keyboard.press("Alt+ArrowDown");
  await expect(cell).toBeFocused();
  expect(await chosen!.evaluate((node) => node === document.activeElement)).toBe(true);
  // Moving the fence separates the two paragraphs and keeps a blank line on both sides.
  const moved = "위\n\n아래\n\n" + database;
  expect((await e.read()).text).toBe(moved);
  await page.keyboard.press("Control+s");
  await expect.poll(async () => (await e.read()).saved).toBe(moved);
  await page.keyboard.press("Escape");
  expect(await call(e, "marked")).toBe("위\n\n아래\n¦\n" + database);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(cell).toBeFocused();
  expect((await e.read()).text).toBe("위\n\n" + database + "\n\n아래");
  await page.keyboard.press("Control+Shift+KeyK");
  await expect(grid).toHaveCount(0);
  expect((await e.read()).text).not.toContain("devbox-db");
});

test("a database keeps the host, scroll and composition across redraws and view changes", async ({ editor: e }) => {
  const { page, ime } = e;
  const text = "위\n\n" + database + "\n아래\n" + "글\n\n".repeat(170);
  await e.open(text, { views: true });
  const box = page.locator(".cm-note-database");
  const grid = box.getByRole("grid");
  await expect(grid).toBeVisible();
  const original = await grid.evaluateHandle((el) => el.closest("[data-database-host]")!);
  await grid.evaluate((el) => {
    el.scrollTop = 960;
  });
  await expect.poll(() => grid.evaluate((el) => el.scrollTop)).toBe(960);
  const input = box.getByRole("textbox", { name: "시험 입력" });
  await call(e, "lock", true);
  await call(e, "databaseInput");
  await input.focus();
  await ime.type("한", { finish: false });
  const pending = await e.read();
  expect(pending.starts - pending.ends).toBe(1);
  const scroller = page.locator(".cm-scroller");
  const top = await scroller.evaluate((el) => el.scrollTop);
  await scroller.evaluate((el) => {
    el.scrollTop += 1000;
  });
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBeGreaterThanOrEqual(top + 999);
  await scroller.evaluate((el, y) => {
    el.scrollTop = y;
  }, top);
  await expect(input).toBeFocused();
  const next = "바깥\n\n" + text;
  await e.outside(next);
  await expect.poll(() => call(e, "storedText")).toBe(next);
  expect(await e.read()).toMatchObject({ text, starts: 1, ends: 0 });
  await ime.commit();
  await expect.poll(async () => (await e.read()).text).toBe(next);
  await expect(input).toHaveValue("한");
  await expect(input).toBeFocused();
  const done = await e.read();
  expect(done.starts).toBe(done.ends);
  expect(done.starts).toBe(pending.starts);
  expect(done.ends).toBe(1);
  const choose = (name: string) => page.getByRole("button", { name, exact: true }).click();
  for (const name of ["읽기", "편집"]) {
    await choose(name);
    const shown = name === "읽기" ? page.getByLabel("읽기").getByRole("grid") : grid;
    await expect(shown).toBeVisible();
    expect(await shown.evaluate((node, host) => node.closest("[data-database-host]") === host, original)).toBe(true);
    await expect.poll(() => shown.evaluate((el) => el.scrollTop)).toBe(960);
  }
  await expect(input).toHaveValue("한");
  expect((await e.read()).failed).toBe(0);
});

test("a database resizes, stays usable when locked and shows matches only in source", async ({ editor: e }) => {
  const { page } = e;
  const before = "위\n";
  const after = "\n아래";
  await e.open(before + database + after, { views: true });
  const box = page.locator(".cm-note-database");
  const cell = box.getByRole("gridcell", { selected: true });
  await expect(cell).toBeVisible();
  await call(e, "lock", true);
  await call(e, "focus");
  await page.keyboard.press("ArrowDown");
  await expect(cell).toBeFocused();
  await page.keyboard.press("Alt+ArrowDown");
  expect((await e.read()).text).toBe(before + database + after);
  await box.getByRole("tab", { name: "빈 보기" }).click();
  await expect(box.getByText("행이 없습니다.")).toBeVisible();
  const below = page.locator(".cm-line", { hasText: "아래" });
  await below.click({ position: { x: 1, y: 7 } });
  expect(await call(e, "marked")).toBe(before + database + "\n¦아래");
  await page.keyboard.press("ArrowUp");
  await expect(box.getByRole("tab", { name: "전체" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  expect(await call(e, "marked")).toBe("위¦\n" + database + after);
  await call(e, "lock", false);
  await box.getByRole("tab", { name: "전체" }).click();
  await expect(cell).toBeVisible();
  await box.click({ position: { x: 5, y: 2 } });
  await expect(cell).toBeFocused();
  await call(e, "put", "위¦\n" + database + after);
  await page.keyboard.press("Shift+ArrowDown");
  expect(await call(e, "marked")).toContain("¦\n" + database);
  await call(e, "put", before + database.replace("ops", "¦ops¦") + after);
  await expect(box).toHaveAttribute("data-found", "");
  await expect(box.getByText("찾은 글이 정의 안에 있습니다.")).toBeVisible();
  await expect(box).not.toContainText('{"id":"ops"}');
  await call(e, "reverseMatch");
  await page.keyboard.press("Tab");
  await expect(box.getByRole("button", { name: "원문에서 보기" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "원문", exact: true })).toHaveAttribute("aria-pressed", "true");
  expect(await call(e, "marked")).toContain("¦ops¦");
});

test("a database alone leaves by Tab in either direction or makes room after Escape", async ({ editor: e }) => {
  const { page } = e;
  await e.open(database, { views: true });
  const box = page.locator(".cm-note-database");
  const cell = box.getByRole("gridcell", { selected: true });
  await expect(cell).toBeVisible();
  await page.evaluate(() => {
    const button = document.createElement("button");
    button.textContent = "다음 요소";
    document.body.append(button);
  });
  await cell.focus();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "다음 요소" })).toBeFocused();
  await box.getByRole("tab", { name: "전체" }).focus();
  await page.keyboard.press("Shift+Tab");
  await expect(page.getByRole("group", { name: "노트 보기" }).locator(":focus")).toHaveCount(1);
  await cell.focus();
  await page.keyboard.press("Escape");
  expect(await call(e, "marked")).toBe("¦" + database);
  await e.ime.type("한");
  expect(await e.read()).toMatchObject({ text: "한\n\n" + database, starts: 1, ends: 1 });
});

withDaemon("a board drag and a menu move each write once and leave the editor alone", async ({ page, stack }) => {
  const options = ["진행 중", "완료", "보류", "검토", "준비", "대기", "시작", "중단", "예정"].map((name, i) => ({
    name,
    value: "step" + i,
  }));
  const definition = {
    version: 1,
    id: "ops",
    fields: [{ key: "state", name: "상태", type: "status", options }],
    views: [{ id: "board", name: "보드", type: "board", columns: [], groupBy: "state", filters: [], sort: [] }],
  };
  const source = "본문\n\n~~~devbox-db\n" + JSON.stringify(definition) + "\n~~~\n";
  const folder = join(stack.home, "notes");
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "ops.md"), source);
  writeFileSync(join(folder, "check.md"), "---\ntitle: 점검\ndevbox-row: ops/a\nstate: step0\n---\n메모\n");
  let writes = 0;
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (
        typeof payload !== "string" &&
        payload[4] === 0 &&
        JSON.parse(new TextDecoder().decode(decodeFrame(payload).body)).method === "notes.row_update"
      )
        writes++;
    }),
  );
  await page.setViewportSize({ width: 1800, height: 850 });
  await page.goto(at("/notes", stack.gatewayUrl) + "&path=ops.md");
  const editor = page.getByRole("textbox", { name: "노트 편집기" });
  await expect(editor).toBeVisible({ timeout: 15000 });
  await page.getByRole("group", { name: "노트 보기" }).getByRole("button", { name: "원문", exact: true }).click();
  await page.getByRole("button", { name: "미리보기 분할" }).click();
  const board = page.getByRole("region", { name: "데이터베이스의 보드" });
  const card = board.getByRole("button", { name: "점검" });
  await expect(card).toBeVisible({ timeout: 15000 });
  const same = (await card.boundingBox())!;
  const next = (await board.getByText("완료", { exact: true }).boundingBox())!;
  const text = (await editor.locator(".cm-line").first().boundingBox())!;
  const original = await editor.innerText();
  for (const target of [same, text, { x: -50, y: -50 }, "Escape", next]) {
    await card.hover();
    await page.mouse.down();
    const point = typeof target === "string" ? next : target;
    await page.mouse.move(point.x + 12, point.y + 8, { steps: 4 });
    if (target === "Escape") await page.keyboard.press("Escape");
    await page.mouse.up();
    if (target === next)
      await expect(board.getByRole("group", { name: "완료 1" }).getByRole("button", { name: "점검" })).toBeFocused();
    expect(writes).toBe(target === next ? 1 : 0);
    expect(await editor.innerText()).toBe(original);
  }
  await page.keyboard.press("ContextMenu");
  await page.getByRole("menuitem", { name: "다른 열로 이동…" }).click();
  const search = page.getByRole("combobox", { name: "선택지 찾기" });
  await expect(search).toBeFocused();
  const ime = new Ime(page, await page.context().newCDPSession(page));
  await ime.type("진행", { finish: false });
  await ime.enter("swallowed");
  await expect(search).toHaveValue("진행");
  await page.keyboard.press("Enter");
  await expect(board.getByRole("group", { name: "진행 중 1" }).getByRole("button", { name: "점검" })).toBeFocused();
  expect(writes).toBe(2);
  expect(await editor.innerText()).toBe(original);
  // Capture keeps delivering coordinates inside the lane even above the preview's clipping edge.
  await card.hover();
  await page.mouse.down();
  await page.mouse.move(next.x + 12, next.y + 8, { steps: 3 });
  await expect(board.locator("[data-over]")).toHaveCount(1);
  const clipped = await board.evaluate((node) => {
    const body = node.closest<HTMLElement>("[data-preview]")!;
    const pane = body.parentElement!;
    body.style.paddingBottom = pane.clientHeight + "px";
    const edge = pane.getBoundingClientRect().top;
    pane.scrollTop += node.getBoundingClientRect().top - edge + 24;
    const rect = node.querySelector('[data-option="step1"]')!.getBoundingClientRect();
    return { x: rect.left + 24, y: rect.top + 10, edge, bottom: rect.bottom };
  });
  expect(clipped.y).toBeLessThan(clipped.edge);
  expect(clipped.bottom).toBeGreaterThan(clipped.edge);
  await page.mouse.move(clipped.x, clipped.y);
  await expect(board.locator("[data-over]")).toHaveCount(0);
  await page.mouse.up();
  await expect(board.getByRole("group", { name: "진행 중 1" })).toBeAttached();
  expect(writes).toBe(2);
  expect(readFileSync(join(folder, "ops.md"), "utf8")).toBe(source);
});

withDaemon(
  "a composing table cell survives a refresh, wheel scrolling and an outside edit",
  async ({ page, stack }) => {
    const folder = join(stack.home, "notes");
    mkdirSync(folder, { recursive: true });
    const definition = {
      version: 1,
      id: "ops",
      fields: [
        { type: "text", name: "메모", key: "memo" },
        { type: "date", name: "날짜", key: "day" },
      ],
      views: [
        {
          id: "all",
          name: "전체",
          type: "table",
          columns: ["memo", "day"],
          filters: [],
          sort: [{ key: "title", dir: "asc" }],
        },
      ],
    };
    const file = join(folder, "ops.md");
    let source = "본문\n\n~~~devbox-db\n" + JSON.stringify(definition) + "\n~~~\n";
    writeFileSync(file, source);
    const row = (n: number) =>
      "---\ntitle: 점검" + String(n).padStart(2, "0") + "\ndevbox-row: ops/r" + n + "\nday: 2026-12-30\n---\n";
    for (let i = 0; i < 55; i++) writeFileSync(join(folder, "row" + i + ".md"), row(i));
    const saved: unknown[] = [];
    const changedDay = "2026-12-31";
    let refreshed = false;
    let received = false;
    page.on("websocket", (socket) => {
      socket.on("framereceived", ({ payload }) => {
        if (typeof payload === "string" || payload[4] !== 0) return;
        const response = JSON.parse(new TextDecoder().decode(decodeFrame(payload).body));
        if (response.type !== "response") return;
        const groups: RowGroup[] | undefined = response.result?.groups;
        if (
          Array.isArray(groups) &&
          groups.some((group) => group.rows?.some((item) => item.id === "r1" && item.cells.day?.value === changedDay))
        )
          refreshed = true;
        if (response.result?.key?.path === "ops.md" && response.result.text?.startsWith("앞에 새 글")) received = true;
      });
      socket.on("framesent", ({ payload }) => {
        if (typeof payload === "string" || payload[4] !== 0) return;
        const request = JSON.parse(new TextDecoder().decode(decodeFrame(payload).body));
        if (request.method === "notes.row_update") saved.push(request.params);
      });
    });
    await page.goto(at("/notes", stack.gatewayUrl) + "&path=ops.md");
    const grid = page.getByRole("grid", { name: "데이터베이스의 표" });
    await expect(grid).toHaveAttribute("aria-rowcount", "56", { timeout: 15000 });
    const ime = new Ime(page, await page.context().newCDPSession(page));
    const words = ["완료", "한글", "입력"];
    for (const [i, word] of words.entries()) {
      await grid.evaluate((el) => {
        el.scrollTop = 0;
      });
      const cell = grid.getByRole("row").filter({ hasText: "점검00" }).getByRole("gridcell").nth(1);
      await cell.dblclick();
      const input = grid.getByRole("textbox");
      await expect(input).toBeFocused();
      const control = await input.elementHandle();
      await control.evaluate((el) => {
        for (const name of ["compositionstart", "compositionend"])
          el.addEventListener(name, () => {
            el.setAttribute(name, String(Number(el.getAttribute(name)) + 1));
          });
      });
      for (let n = 0; n < 5; n++) await page.keyboard.press("Control+z");
      await page.keyboard.press("Control+a");
      await ime.type(word, { finish: false });
      if (!i) {
        // Body-only edits do not invalidate a database. Wait for this field, even if another read races it.
        writeFileSync(join(folder, "row1.md"), row(1).replace("2026-12-30", changedDay));
        await expect.poll(() => refreshed).toBe(true);
      } else if (i === 1) {
        const rect = (await grid.boundingBox())!;
        await page.mouse.move(rect.x + 50, rect.y + 90);
        await page.mouse.wheel(0, 1300);
        await expect.poll(() => grid.evaluate((el) => el.scrollTop)).toBeGreaterThan(800);
      } else {
        source = "앞에 새 글\n" + source;
        writeFileSync(file, source);
        await expect.poll(() => received).toBe(true);
      }
      await expect(input).toBeFocused();
      const order = (["swallowed", "passes", "after"] as const)[i]!;
      await ime.enter(order);
      if (i === 2) await expect(page.getByText("앞에 새 글", { exact: true })).toBeVisible();
      if (order !== "after") await expect(input).toHaveValue(word);
      const counts = await control.evaluate((el) =>
        ["compositionstart", "compositionend"].map((name) => Number(el.getAttribute(name))),
      );
      expect(counts[0]).toBeGreaterThan(0);
      expect(counts[0]).toBe(counts[1]);
      await control.dispose();
      if (order === "after") await expect.poll(() => saved.length).toBe(i + 1);
      else {
        expect(saved).toHaveLength(i);
        await page.keyboard.press("Enter");
      }
      await expect.poll(() => saved.length).toBe(i + 1);
      expect(saved[i]).toMatchObject({
        path: "row0.md",
        row: "r0",
        change: { kind: "set", key: "memo", was: words[i - 1] ?? null, value: word },
      });
      await expect(cell).toContainText(word);
      await expect(cell).not.toContainText("저장하는 중");
      expect(readFileSync(file, "utf8")).toBe(source);
      if (order === "after") {
        await cell.focus();
        await page.keyboard.press("Enter");
        await expect(input).toHaveValue(word);
        await input.press("Escape");
        expect(saved).toHaveLength(i + 1);
      }
      const memo = readFileSync(join(folder, "row0.md"), "utf8").match(/^memo: ["']?([^"'\n]+)["']?$/m);
      expect(memo?.[1]).toBe(word);
    }
    const dateCell = grid.getByRole("row").filter({ hasText: "점검00" }).getByRole("gridcell").nth(2);
    await dateCell.dblclick();
    const date = grid.getByPlaceholder("2026-12-24");
    await expect(date).toHaveValue("2026-12-30");
    await date.fill("2028-02-");
    await date.press("Enter");
    await expect(date).toBeFocused();
    await expect(grid.getByRole("alert")).toBeVisible();
    expect(saved).toHaveLength(3);
    await date.blur();
    await page.getByRole("button", { name: "다시 고치기" }).click();
    const repair = page.getByPlaceholder("2026-12-24");
    await expect(repair).toHaveValue("2028-02-");
    await repair.press("Escape");
    await page.getByRole("button", { name: "버리기", exact: true }).click();
    await dateCell.dblclick();
    await date.fill("");
    await date.press("Enter");
    await expect.poll(() => saved.length).toBe(4);
    expect(saved[3]).toMatchObject({
      path: "row0.md",
      row: "r0",
      change: { kind: "set", key: "day", was: "2026-12-30", value: null },
    });
    await expect(dateCell).not.toContainText("저장하는 중");
    expect(readFileSync(join(folder, "row0.md"), "utf8")).toMatch(/^day: *$/m);
    await page.getByRole("button", { name: "원문", exact: true }).click();
    await expect(page.getByRole("textbox", { name: "노트 편집기" })).toContainText("앞에 새 글");
    expect(readFileSync(file, "utf8")).toBe(source);
  },
);
