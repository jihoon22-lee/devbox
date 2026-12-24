import { existsSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./support";

test("activity aliases survive reload and stay out of the project list", async ({ page, stack }) => {
  const projectId = await stack.gammaProjectId();
  await page.goto(`/settings?tab=activity&gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  const picker = page.getByRole("combobox", { name: "별칭을 설정할 프로젝트" });
  await picker.selectOption(projectId);
  const input = page.getByRole("textbox", { name: "창 제목 별칭" });
  await input.fill("주문 처리\nNorth API");
  await page.getByRole("button", { name: "별칭 저장" }).click();
  await expect(page.getByText("별칭을 저장했습니다.")).toBeVisible();
  await page.reload();
  // The address of settings is cleaned once it was opened, and the chosen tab is not saved.
  await page.goto(`/settings?tab=activity&gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await picker.selectOption(projectId);
  await expect(input).toHaveValue("주문 처리\nNorth API");
  expect(JSON.stringify(await stack.rpc("projects.list", {}))).not.toContain("North API");
  await stack.rpc("projects.set_activity_aliases", {
    id: projectId,
    expected: ["주문 처리", "North API"],
    aliases: [],
  });
  await expect(input).toHaveValue("");
});

test("scan, persist across reload, and remove only the registration", async ({ page, stack }, testInfo) => {
  await page.goto(`/?gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.keyboard.press("Control+Shift+O");
  await page
    .getByRole("dialog", { name: "프로젝트", exact: true })
    .getByRole("button", { name: "프로젝트 추가", exact: true })
    .click();
  const addDialog = page.getByRole("dialog", { name: "프로젝트 추가", exact: true });
  await addDialog.getByRole("button", { name: /alpha/ }).click();
  await expect(addDialog.getByRole("button", { name: /alpha.*추가됨/ })).toBeDisabled();
  await addDialog.getByRole("button", { name: "닫기", exact: true }).click();
  await expect(addDialog).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "프로젝트 전환" })).toHaveText(/alpha/);
  await page.screenshot({ path: testInfo.outputPath("main-frame.png") });
  await page.reload();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.keyboard.press("Control+Shift+O");
  const path = join(stack.home, "projects/alpha");
  await expect(page.getByText(path, { exact: true })).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("project-switcher.png") });
  await page.getByRole("button", { name: "alpha 제거", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "프로젝트 제거", exact: true })).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("confirm-remove.png") });
  await page.getByRole("button", { name: "프로젝트 제거", exact: true }).click();
  await expect(page.getByText(path, { exact: true })).toHaveCount(0);
  expect(existsSync(path)).toBe(true);
  await page.reload();
  await page.keyboard.press("Control+Shift+O");
  await expect(page.getByText("프로젝트가 없습니다. 프로젝트 추가로 폴더를 고르세요.")).toBeVisible();
});

test("manual path reports typed Korean errors and accepts an absolute directory", async ({ page, stack }) => {
  await page.goto("/");
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.keyboard.press("Control+Shift+O");
  await page
    .getByRole("dialog", { name: "프로젝트", exact: true })
    .getByRole("button", { name: "프로젝트 추가", exact: true })
    .click();
  await page.getByLabel("폴더 경로").fill("relative/path");
  await page.getByRole("button", { name: "추가", exact: true }).click();
  await expect(page.getByText("경로를 열 수 없습니다: relative/path", { exact: true })).toBeVisible();
  await page.getByLabel("폴더 경로").fill(join(stack.home, "projects/beta"));
  await page.getByRole("button", { name: "추가", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "프로젝트 추가", exact: true })).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "프로젝트 전환" })).toHaveText(/beta/);
});
