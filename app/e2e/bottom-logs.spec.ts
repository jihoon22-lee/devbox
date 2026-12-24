import { appendFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { expect, type Stack, test } from "./support";

async function openMinimumLogs(page: Page, stack: Stack, path?: string) {
  const id = await stack.gammaProjectId();
  await page.addInitScript(
    ({ id, path }) => {
      localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 }));
      localStorage.setItem(
        "devbox.layout",
        JSON.stringify({ state: { bottomOpen: true, bottomHeight: 120 }, version: 0 }),
      );
      if (path) {
        localStorage.setItem(
          "devbox.pinnedLogSources",
          JSON.stringify({ state: { byProject: { [id]: [{ kind: "file", path }] } }, version: 0 }),
        );
      }
    },
    { id, path },
  );
  await page.goto(`/agents?gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await expect(page.getByText("데몬 연결됨", { exact: true })).toBeVisible();
  const panel = page.getByRole("region", { name: "하단 패널" });
  await panel.getByRole("tab", { name: "로그", exact: true }).click();
  await expect(panel.getByRole("separator")).toHaveAttribute("aria-valuenow", "120");
  return panel.getByRole("tabpanel", { name: "로그" });
}

async function panelHeight(page: Page, height: number) {
  const separator = page.getByRole("region", { name: "하단 패널" }).getByRole("separator");
  const box = (await separator.boundingBox())!;
  const now = Number(await separator.getAttribute("aria-valuenow"));
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 - (height - now));
  await page.mouse.up();
  await expect(separator).toHaveAttribute("aria-valuenow", String(height));
}

async function expectFooterFits(tab: Locator) {
  const tools = tab.getByRole("button", { name: "로그 도구" });
  const bounds = await tools.evaluate((button) => {
    const tab = button.closest('[role="tabpanel"]')!.getBoundingClientRect();
    const footer = button.parentElement!.getBoundingClientRect();
    return { above: footer.top - tab.top, below: tab.bottom - footer.bottom };
  });
  expect(bounds.above).toBeGreaterThanOrEqual(-0.5);
  expect(bounds.below).toBeGreaterThanOrEqual(-0.5);
  await tools.click({ trial: true });
}

for (const connected of [true, false]) {
  test(`minimum log panel keeps the footer reachable with ${connected ? "connected" : "disconnected"} empty history`, async ({
    page,
    stack,
  }) => {
    const tab = await openMinimumLogs(page, stack);
    await expect(tab.getByText("로그 소스를 추가해 주세요.")).toBeVisible();
    if (!connected) {
      await stack.stopDaemon();
      await expect(tab.getByText("데몬 연결을 기다리는 중입니다.")).toBeVisible();
    }
    await expectFooterFits(tab);
    if (!connected) {
      // Exercise a user's increased text spacing with both real status messages.
      await page.addStyleTag({ content: '[role="tabpanel"] p { line-height: 4; }' });
      const status = tab.getByRole("region", { name: "로그 상태" });
      expect(await status.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
      await status.focus();
      await page.keyboard.press("End");
      await expect.poll(() => status.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
      await expectFooterFits(tab);
    }
    const tools = tab.getByRole("button", { name: "로그 도구" });
    await tools.focus();
    await page.keyboard.press("Enter");
    await expect(tools).toHaveAttribute("aria-expanded", "true");
    await expectFooterFits(tab);
    await page.keyboard.press("Tab");
    await expect(tab.getByLabel("파일 위치 열기")).toBeFocused();
    await tools.click();
    await expect(tools).toHaveAttribute("aria-expanded", "false");
  });
}

test("minimum log panel keeps search results and live lines inside their list", async ({ page, stack }) => {
  const path = join(stack.home, "projects", "gamma", "bottom-panel.log");
  writeFileSync(path, Array.from({ length: 300 }, (_, i) => `retained line ${i}\n`).join(""));
  const tab = await openMinimumLogs(page, stack, path);
  const tools = tab.getByRole("button", { name: "로그 도구" });
  await tools.click();
  await tab.getByLabel("로그 검색").fill("retained line");
  await tab.getByRole("button", { name: "지난 로그 검색" }).click();
  await tools.click();
  await expect(tab.getByText("검색 결과 200줄")).toBeVisible();
  await expectFooterFits(tab);
  const list = tab.getByRole("log", { name: "로그 줄" });
  expect(await list.evaluate((el) => [el.clientHeight > 0, el.scrollHeight > el.clientHeight])).toEqual([true, true]);
  await list.focus();
  await page.keyboard.press("PageDown");
  await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  expect(await tab.evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(0);

  await tab.getByRole("button", { name: "실시간 로그" }).click();
  appendFileSync(path, "live ".repeat(1000) + "\n" + "new line\n".repeat(300));
  await expect(tab.getByText("따라가는 중 · 301줄")).toBeVisible();
  await expectFooterFits(tab);
  expect(await list.evaluate((el) => el.clientHeight)).toBeGreaterThanOrEqual(24);
  const scrollable = await tab.evaluate((root) =>
    [...root.querySelectorAll("*")]
      .filter((el) => ["auto", "scroll"].includes(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight)
      .map((el) => el.getAttribute("role")),
  );
  expect(scrollable).toEqual(["log"]);

  // Picking needs real layout: drag over two rows, then quote them from the menu.
  await panelHeight(page, 320);
  const rows = list.locator("[data-source]");
  await list.focus();
  await page.keyboard.press("End");
  const [first, second] = [rows.filter({ hasText: "new line" }).nth(-2), rows.filter({ hasText: "new line" }).nth(-1)];
  const from = (await first.boundingBox())!;
  const to = (await second.boundingBox())!;
  await page.mouse.move(from.x + 200, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 220, to.y + to.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(list.locator("[data-picked]")).toHaveCount(2);
  await second.click({ button: "right" });
  await page.getByRole("menuitem", { name: "대화에 인용" }).click();
  const dialog = page.getByRole("dialog", { name: "대화에 인용" });
  await expect(dialog.getByText("줄 2개 · 가린 곳 0개")).toBeVisible();
  await expect(dialog.getByTestId("quote-text")).toContainText("출처: " + path);
  await dialog.getByRole("button", { name: "닫기", exact: true }).click();

  // One jump past the last row, without an event on the rows between.
  await list.focus();
  await page.keyboard.press("Escape");
  await page.keyboard.press("End");
  const third = (await rows.nth(-3).boundingBox())!;
  const bounds = (await list.boundingBox())!;
  await page.mouse.move(third.x + 200, third.y + third.height / 2);
  await page.mouse.down();
  await page.mouse.move(third.x + 220, bounds.y + bounds.height + 30);
  await page.mouse.up();
  await expect(list.locator("[data-picked]")).toHaveCount(3);

  // A press that does not move picks nothing while the followed log goes on.
  const still = (await rows.nth(-3).boundingBox())!;
  await page.mouse.move(still.x + 200, still.y + still.height / 2);
  await page.mouse.down();
  appendFileSync(path, "later line\n".repeat(3));
  await expect(tab.getByText("따라가는 중 · 304줄")).toBeVisible();
  await page.mouse.up();
  await expect(list.locator("[data-picked]")).toHaveCount(0);
});
