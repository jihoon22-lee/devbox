import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./support";

test("local diagnostics show the owned daemon and a completed project search without query content", async ({
  page,
  stack,
}, info) => {
  const projectId = await stack.gammaProjectId();
  const gateway = encodeURIComponent(stack.gatewayUrl);
  const marker = "ownedPerformanceNeedle";
  writeFileSync(join(stack.home, "projects/gamma/owned-timing.ts"), `export const ${marker} = true;\n`);
  await page.addInitScript(
    (id) => localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 })),
    projectId,
  );
  await page.setViewportSize({ width: 1366, height: 1050 });
  await page.goto(`/search?gateway=${gateway}&renderer=dom`);
  await expect(page.getByRole("checkbox", { name: /현재 프로젝트만/ })).toBeChecked();
  await page.getByRole("textbox", { name: "검색어" }).fill(marker);
  await page.getByRole("button", { name: "검색", exact: true }).click();
  await expect(page.getByRole("button", { name: /owned-timing.ts/ })).toBeVisible();
  await expect(page.getByText(/검색 중…/)).toHaveCount(0);
  await page.getByRole("button", { name: "설정", exact: true }).click();
  await page.getByRole("tab", { name: "성능", exact: true }).click();
  const panel = page.getByRole("tabpanel", { name: "성능" });
  const daemon = panel.getByRole("region", { name: "데몬 자원" });
  await expect(daemon).toContainText(/\d+\.\d{2} MiB/);
  await expect(daemon).toContainText(/\d+\.\d{2}%/);
  await expect(panel.getByRole("region", { name: "RPC 응답" })).toContainText(/성공 [1-9]\d*건/);
  await expect(panel.getByRole("region", { name: "연결과 구독" })).toContainText(/활성 [1-9]\d*개/);
  await expect(panel.getByRole("row", { name: /gamma/ })).toContainText(/\d+ ms/);
  await expect(panel).not.toContainText(marker);
  await expect(panel).not.toContainText("owned-timing.ts");
  await page.screenshot({ path: info.outputPath("performance.png") });
  const measure = panel.getByRole("button", { name: "다시 측정" });
  await measure.click();
  await expect(measure).toBeEnabled();
  await expect(daemon).toContainText("MiB");
  // At the smallest desktop size, with the maximum scale, controls remain reachable.
  await page.setViewportSize({ width: 960, height: 600 });
  await page.evaluate(() => {
    localStorage.setItem("devbox.uiScale", "1.5");
  });
  await page.goto(`/settings?tab=performance&gateway=${gateway}&renderer=dom`);
  await expect.poll(() => page.evaluate(() => document.documentElement.style.zoom)).toBe("1.5");
  await expect(daemon).toContainText("MiB");
  await expect(panel).toContainText("완료된 검색이 없습니다");
  expect(await panel.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await measure.click({ trial: true });
  await page.screenshot({ path: info.outputPath("performance-zoom.png") });
});
