import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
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
