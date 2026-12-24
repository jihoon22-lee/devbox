import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, test } from "./support";

test("favourite and recent notes follow a move and never stand in another note for a lost one", async ({
  page,
  stack,
}) => {
  // The default vault `~/notes` of the fixture HOME. Two notes share a name.
  const vault = join(stack.home, "notes");
  const write = (path: string, text: string) => {
    mkdirSync(dirname(join(vault, path)), { recursive: true });
    writeFileSync(join(vault, path), text);
  };
  write("개발/점검.md", "개발 점검 본문\n");
  write("운영/점검.md", "운영 점검 본문 [[기록/메모]]\n");
  write("기록/메모.md", "메모 본문\n");
  // A file written while the daemon is still adding the watch of its new folder can be missed; a start reads all.
  await stack.stopDaemon();
  await stack.startDaemon();
  await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const list = page.getByRole("log", { name: "노트 목록" });
  const inTree = (path: string) => list.locator(`button[title="${path}"]:not([aria-label])`);
  const row = (name: string) => list.getByRole("button", { name, exact: true });
  const pane = (path: string) =>
    page.locator(`[data-pane-target*='${path}']`).getByRole("textbox", { name: "노트 편집기" });

  await inTree("운영/점검.md").click({ timeout: 15_000 });
  const star = page.getByRole("article").getByRole("button", { name: "즐겨찾기", exact: true });
  await star.click();
  await expect(star).toHaveAttribute("aria-pressed", "true");

  await inTree("운영/점검.md").dragTo(inTree("기록"));
  await expect.poll(() => existsSync(join(vault, "기록/점검.md")), { timeout: 10_000 }).toBe(true);
  await inTree("기록/메모.md").click();
  await expect(pane("기록/메모.md")).toContainText("메모 본문");
  // Both lists name the new place.
  await row("점검 기록").first().click();
  await expect(pane("기록/점검.md")).toContainText("운영 점검 본문");
  await inTree("기록/메모.md").click();
  await expect(pane("기록/메모.md")).toContainText("메모 본문");
  await page.getByRole("complementary", { name: "백링크" }).getByRole("button").click();
  await expect(pane("기록/점검.md")).toContainText("운영 점검 본문");

  // Onto the favourites: nothing moves.
  await inTree("기록/메모.md").dragTo(row("즐겨찾기"));
  await inTree("기록/메모.md").dragTo(row("점검 기록").first());
  await page.waitForTimeout(500);
  expect(existsSync(join(vault, "기록/메모.md"))).toBe(true);
  expect(existsSync(join(vault, "메모.md"))).toBe(false);

  await inTree("기록/메모.md").dblclick();
  rmSync(join(vault, "기록/점검.md"));
  const lost = row("점검 기록").first();
  await expect(lost).toHaveAttribute("aria-disabled", "true", { timeout: 10_000 });
  await lost.click({ force: true });
  await expect(page.locator("[data-pane-target*='개발/점검.md']")).toHaveCount(0);

  await page.reload();
  // The lost favourite, the lost recent note and the other recent one.
  await expect(row("점검 기록")).toHaveCount(2, { timeout: 15_000 });
  await expect(row("메모 기록")).toBeVisible();
});

test("a note made from a template in a folder is in that folder and opens as a normal tab", async ({ page, stack }) => {
  const vault = join(stack.home, "notes");
  mkdirSync(join(vault, "templates"), { recursive: true });
  mkdirSync(join(vault, "운영"), { recursive: true });
  writeFileSync(join(vault, "templates/회의록.md"), "# {{title}}\n\n## 안건\n");
  writeFileSync(join(vault, "운영/점검.md"), "점검 본문\n");
  await stack.stopDaemon();
  await stack.startDaemon();
  await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const list = page.getByRole("log", { name: "노트 목록" });
  await list.getByRole("button", { name: "운영 메뉴" }).click({ timeout: 15_000 });
  await page.getByRole("menuitem", { name: "여기에 템플릿으로 만들기…" }).click();
  const dialog = page.getByRole("dialog", { name: "템플릿으로 노트 만들기" });
  await dialog.getByRole("textbox", { name: "제목" }).fill("주간 회의");
  await expect(dialog.getByRole("combobox", { name: "폴더" })).toHaveValue("운영");
  await dialog.getByRole("radio", { name: "회의록" }).check();
  await dialog.getByRole("button", { name: "만들기" }).click();

  await expect(dialog).toBeHidden();
  const note = "운영/주간 회의.md";
  await expect(
    page.locator(`[data-pane-target*='${note}']`).getByRole("textbox", { name: "노트 편집기" }),
  ).toContainText("안건");
  await expect(
    page.locator(`[data-pane-target*='${note}']`).getByRole("textbox", { name: "노트 편집기" }),
  ).toBeFocused();
  expect(readFileSync(join(vault, note), "utf8")).toBe("# 주간 회의\n\n## 안건\n");
  await expect(list.locator(`button[title="${note}"]:not([aria-label])`)).toBeVisible();
  // A normal tab: the next note pressed opens beside it, not over it.
  await list.locator('button[title="운영/점검.md"]:not([aria-label])').click();
  await expect(page.getByRole("tab", { name: /주간 회의/ })).toBeVisible();
  await expect(page.getByRole("tab", { name: /점검/ })).toBeVisible();
});

test("a link in the preview opens the note it names at its heading", async ({ page, stack }) => {
  const vault = join(stack.home, "notes");
  mkdirSync(vault, { recursive: true });
  const lines = (word: string) => Array.from({ length: 80 }, (_, i) => `${word} ${i}`).join("\n\n");
  writeFileSync(join(vault, "시작.md"), "[둘째로](성능%2030%25%20개선.md#둘째)\n");
  writeFileSync(join(vault, "성능 30% 개선.md"), `## 첫째\n\n${lines("앞")}\n\n## 둘째\n\n${lines("뒤")}\n`);
  await stack.stopDaemon();
  await stack.startDaemon();
  await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const list = page.getByRole("log", { name: "노트 목록" });
  await list.locator('button[title="시작.md"]:not([aria-label])').click({ timeout: 15_000 });
  await page.getByRole("button", { name: "미리보기 분할" }).click();
  await page.getByRole("region", { name: "미리보기" }).getByRole("link", { name: "둘째로" }).click();

  const editor = page.locator("[data-pane-target*='성능 30% 개선.md']").getByRole("textbox", { name: "노트 편집기" });
  // Its `##` is hidden while the cursor is elsewhere.
  const heading = editor.locator(".cm-line", { hasText: /^둘째$/ });
  // How far the heading is from the top of what the editor shows.
  const below = async () => {
    const [line, scroller] = await Promise.all([
      heading.boundingBox(),
      editor.locator("xpath=ancestor::*[contains(@class,'cm-scroller')]").boundingBox(),
    ]);
    return line && scroller ? Math.abs(line.y - scroller.y) : Number.POSITIVE_INFINITY;
  };
  await expect.poll(below, { timeout: 15_000 }).toBeLessThan(30);
});

test("the second heading of one name in the outline comes to the top of the editor", async ({ page, stack }) => {
  const vault = join(stack.home, "notes");
  mkdirSync(vault, { recursive: true });
  const lines = (word: string) => Array.from({ length: 80 }, (_, i) => `${word} ${i}`).join("\n\n");
  // Enough headings for the outline to want more than its box in a narrow pane.
  const more = Array.from({ length: 40 }, (_, i) => `## 항목 ${i}`).join("\n\n");
  writeFileSync(join(vault, "장애.md"), `## 준비\n\n${lines("앞")}\n\n## 준비\n\n${lines("뒤")}\n\n${more}\n`);
  writeFileSync(join(vault, "기록.md"), "[[장애]]\n");
  await stack.stopDaemon();
  await stack.startDaemon();
  await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const list = page.getByRole("log", { name: "노트 목록" });
  await list.locator('button[title="장애.md"]:not([aria-label])').click({ timeout: 15_000 });
  const outline = page.getByRole("navigation", { name: "목차" });
  await outline.getByRole("button", { name: "준비" }).nth(1).click();

  const editor = page.getByRole("textbox", { name: "노트 편집기" });
  await expect(editor).toBeFocused();
  // How far the second heading is from the top of what the editor shows.
  const top = async () => {
    const [heading, scroller] = await Promise.all([
      editor.locator(".cm-line", { hasText: "## 준비" }).last().boundingBox(),
      editor.locator("xpath=ancestor::*[contains(@class,'cm-scroller')]").boundingBox(),
    ]);
    return heading && scroller ? Math.abs(heading.y - scroller.y) : Number.POSITIVE_INFINITY;
  };
  await expect(editor.locator(".cm-line", { hasText: /^뒤 0$/ })).toBeInViewport();
  await expect.poll(top, { timeout: 15_000 }).toBeLessThan(30);

  // In a narrow pane the open outline leaves the head line of the backlinks to be pressed.
  await page.setViewportSize({ width: 600, height: 500 });
  await page.getByRole("button", { name: "목차 42" }).click();
  await expect(outline.getByRole("button", { name: "항목 0" })).toBeVisible();
  await page.getByRole("button", { name: "백링크 1" }).click({ timeout: 5_000 });
  await expect(page.getByRole("complementary", { name: "백링크" }).getByRole("button", { name: /기록/ })).toBeVisible();
});

test("a sub-page is made below a note and the parent's link opens it", async ({ page, stack }) => {
  const vault = join(stack.home, "notes");
  mkdirSync(vault, { recursive: true });
  writeFileSync(join(vault, "장애.md"), "부모 글\n");
  await stack.stopDaemon();
  await stack.startDaemon();
  await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const list = page.getByRole("log", { name: "노트 목록" });
  await list.locator('button[title="장애.md"]:not([aria-label])').click({ timeout: 15_000 });
  await page.getByRole("button", { name: "하위 페이지 추가" }).click();
  const dialog = page.getByRole("dialog", { name: "하위 페이지 추가" });
  await dialog.getByRole("textbox", { name: "제목" }).fill("성능 30% 개선");
  await dialog.getByRole("button", { name: "만들기" }).click();

  const child = "장애/성능 30% 개선.md";
  const pane = (path: string) => page.locator(`[data-pane-target*='${path}']`);
  await expect(pane(child).getByRole("textbox", { name: "노트 편집기" })).toBeFocused();
  await expect.poll(() => existsSync(join(vault, child))).toBe(true);
  await expect
    .poll(() => readFileSync(join(vault, "장애.md"), "utf8"), { timeout: 10_000 })
    .toBe("부모 글\n\n[성능 30% 개선](장애/성능%2030%25%20개선.md)\n");

  await page.getByRole("tab", { name: /장애/ }).first().click();
  await pane("장애.md").getByRole("button", { name: "미리보기 분할" }).click();
  // The child's tab stays; pressed again, the link must come to it.
  await page.getByRole("region", { name: "미리보기" }).getByRole("link", { name: "성능 30% 개선" }).click();
  await expect(pane(child).getByRole("textbox", { name: "노트 편집기" })).toBeVisible();
});
