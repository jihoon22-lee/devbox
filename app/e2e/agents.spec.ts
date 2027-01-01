import { readFileSync } from "node:fs";
import { join } from "node:path";
import { installSeen } from "./measure";
import { expect, test } from "./support";

test("new task → approval in terminal → idle → instruct → diff → squash closes", async ({ page, stack }, info) => {
  await page.goto(`/agents?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.keyboard.press("Control+Shift+O");
  await page
    .getByRole("dialog", { name: "프로젝트", exact: true })
    .getByRole("button", { name: "프로젝트 추가", exact: true })
    .click();
  const addDialog = page.getByRole("dialog", { name: "프로젝트 추가", exact: true });
  await addDialog.getByRole("button", { name: /gamma/ }).click();
  await expect(addDialog.getByRole("button", { name: /gamma.*추가됨/ })).toBeDisabled();
  await addDialog.getByRole("button", { name: "닫기", exact: true }).click();
  await expect(addDialog).toBeHidden();
  await expect(page.getByRole("dialog", { name: "프로젝트", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "프로젝트", exact: true })).toBeHidden();
  await page.keyboard.press("Control+Shift+N");
  await page.getByRole("dialog", { name: "새 에이전트 작업" }).getByText("자세히", { exact: true }).click();
  await page.getByLabel("제목", { exact: true }).fill("Fix login");
  await page.getByRole("combobox", { name: "도구", exact: true }).click();
  await page.getByRole("option", { name: "Fake", exact: true }).click();
  // The stub is no Claude Code that can hold a conversation.
  await page.getByRole("radio", { name: "터미널", exact: true }).check();
  await page.getByLabel("지시문", { exact: true }).fill("fix it");
  // Outside [작업 폴더] the title is the form's only text field: Enter there must not start the task.
  await page.getByRole("radio", { name: "프로젝트", exact: true }).check();
  await page.getByLabel("제목", { exact: true }).press("Enter");
  await expect(page.getByRole("button", { name: "시작", exact: true })).toBeEnabled();
  await page.waitForTimeout(1000);
  await expect(page.getByRole("dialog", { name: "새 에이전트 작업", exact: true })).toBeVisible();
  expect((await stack.rpc("agents.list", { includeClosedHours: 24 })).items).toEqual([]);
  await page.getByRole("radio", { name: "작업 폴더", exact: true }).check();
  // Playwright may poll long after the first visible frame. Record that frame
  // in the browser, still requiring both the matching title and the hook text.
  await page.evaluate(installSeen);
  const arrival = await page.evaluateHandle(() => ({
    at: window
      .seen(() => {
        // Selection may hold the preparation section. The row's state and hook text stay live.
        const task = [...document.querySelectorAll('[data-agent-list] section > [data-state="waiting"] button')].find(
          (node) => node.querySelector("strong")?.textContent === "Fix login",
        );
        return task && { root: task, text: "needs Bash", control: task };
      }, 10_000)
      .then((time) => (time === null ? null : Math.ceil(performance.timeOrigin + time))),
  }));
  const createdAt = Date.now();
  await page.getByRole("button", { name: "시작", exact: true }).click();
  const list = page.locator("[data-agent-list]");
  const taskButton = list
    .locator('section > [data-state="waiting"]')
    .getByRole("button")
    .filter({ has: page.getByText("Fix login", { exact: true }) });
  await expect(taskButton).toBeVisible({ timeout: 10_000 });
  await expect(taskButton.getByText("needs Bash", { exact: true })).toBeVisible({ timeout: 2000 });
  const listAt = await arrival.evaluate(({ at }) => at);
  await arrival.dispose();
  if (listAt === null) throw new Error("The waiting task and its hook text did not reach the screen");
  // The started task's own tab, with the address left alone.
  const opened = page.locator('[data-pane-target^="agent:"][data-active]');
  const id = (await opened.getAttribute("data-pane-target"))?.slice("agent:".length);
  expect(id).toBeTruthy();
  // The marker is written immediately before the real CLI Notification hook, so this
  // includes CLI/socket delivery and is stricter than daemon-receipt → list latency.
  const hookAt = Number(BigInt(readFileSync(join(stack.home, `agent-hook-${id}.ns`), "utf8").trim()) / 1_000_000n);
  expect(Number.isFinite(hookAt)).toBe(true);
  const hookToListMs = listAt - hookAt;
  await info.attach("SC3-fixture-latency", {
    body: JSON.stringify({
      createToListMs: listAt - createdAt,
      hookInvocationToListMs: hookToListMs,
      criterionMs: 2000,
      realWindowsHookAcceptance: "deferred Task 24",
    }),
    contentType: "application/json",
  });
  expect(listAt - createdAt).toBeLessThan(10_000);
  expect(hookToListMs).toBeGreaterThanOrEqual(0);
  expect(hookToListMs).toBeLessThan(2000);
  await expect(page.getByRole("button", { name: "알림 1개", exact: true })).toBeVisible();
  await taskButton.click();
  const detail = page.getByRole("article", { name: "에이전트 작업 상세" });
  const compose = detail.getByLabel("에이전트에게 보낼 지시");
  // Text sent now could answer the approval: compose keeps the draft and points to the terminal.
  await compose.fill("yes");
  await compose.press("Control+Enter");
  await expect(detail.getByText("에이전트가 터미널에서 선택을 기다리는 동안에는 보낼 수 없습니다.")).toBeVisible();
  await expect(detail.getByRole("button", { name: /^보내기/ })).toBeDisabled();
  await detail.getByRole("button", { name: "터미널 보기", exact: true }).click();
  const terminal = detail.getByRole("tabpanel", { name: "터미널" }).locator("[data-keyscope=terminal]");
  await expect(terminal.locator(".xterm-rows")).toBeVisible();
  await expect(terminal.getByRole("status")).toHaveCount(0);
  await terminal.click();
  await expect(terminal.locator(".xterm-helper-textarea")).toBeFocused();
  await page.keyboard.type("yes\n");
  const idle = detail.getByText("다음 지시 대기", { exact: true });
  await expect(idle).toBeVisible({ timeout: 10_000 });
  expect((await stack.rpc("agents.get", { id: id as string })).followUps).toEqual([]);
  // The kept draft goes out once the agent waits for its next instruction.
  await compose.press("Control+Enter");
  await expect
    .poll(async () =>
      (await stack.rpc("agents.get", { id: id as string })).followUps.map(({ text, delivery }) => ({ text, delivery })),
    )
    .toEqual([{ text: "yes", delivery: "delivered" }]);
  await expect(idle).toBeVisible({ timeout: 10_000 });
  await detail.getByRole("button", { name: "결과 비교", exact: true }).click();
  const comparison = page.getByRole("dialog", { name: "작업 결과 비교" });
  await comparison.getByRole("button", { name: "선택한 작업 비교" }).click();
  await expect(comparison.getByRole("button", { name: "Fix login 기여 기록" })).toBeVisible({ timeout: 15_000 });
  await comparison.getByText("변경 파일", { exact: true }).click();
  await expect(comparison.getByRole("table")).toContainText("agent.txt");
  await comparison.getByRole("button", { name: "변경 검토" }).click();
  await expect(comparison).toBeHidden();
  await expect(page.getByRole("tab", { name: "변경", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("tabpanel", { name: "변경" })).toContainText("agent.txt");
  await page.getByRole("button", { name: "병합", exact: true }).click();
  await page.getByRole("menuitem", { name: "커밋 하나로 합쳐 병합", exact: true }).click();
  await page.getByRole("dialog", { name: "합친 커밋 메시지" }).getByRole("button", { name: "내용 확인" }).click();
  const confirmation = page.getByRole("dialog", { name: "main에 병합 · 커밋 하나로 합치기 · Fix login", exact: true });
  await expect(confirmation).toContainText("HEAD");
  await confirmation.getByRole("button", { name: "main에 병합 · 커밋 하나로 합치기", exact: true }).click();
  await expect(list.locator('section > [data-state="closed"]').getByText("Fix login", { exact: true })).toBeVisible({
    timeout: 10_000,
  });
  await list.getByRole("button", { name: "정렬 재개", exact: true }).click();
  await expect(
    list
      .getByRole("region", { name: "닫힘(24시간)", exact: true })
      .getByRole("button")
      .filter({ has: page.getByText("Fix login", { exact: true }) }),
  ).toBeVisible({ timeout: 10_000 });
  await expect.poll(async () => (await stack.rpc("agents.get", { id: id as string })).closedHow).toBe("merged");
});

test("Ctrl+Shift+J selects its independently prepared waiting task", async ({ page, stack }) => {
  const id = await stack.waitingAgent();
  await page.goto(`/terminal?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByRole("button", { name: "에이전트 1(입력 대기 1)" })).toBeVisible();
  await page.keyboard.press("Control+Shift+J");
  await expect(page.locator(`[data-pane-target="agent:${id}"][data-active]`)).toBeVisible();
  await expect(page.getByRole("article", { name: "에이전트 작업 상세" })).toContainText("Waiting one");
});

test("grid previews select detail and the independent popout grid streams read-only tiles", async ({ page, stack }) => {
  await stack.waitingAgent();
  await page.goto(`/agents?view=grid&gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const tile = page.getByRole("button", { name: "Waiting one 터미널 미리보기", exact: true });
  await expect(tile).toBeVisible({ timeout: 10_000 });
  await expect(page.getByRole("region", { name: "에이전트 터미널 격자" }).locator(".xterm-rows")).toBeVisible();
  const popupPromise = page.waitForEvent("popup");
  await page
    .getByRole("region", { name: "에이전트 터미널 격자" })
    .locator("..")
    .getByRole("button", { name: "새 창으로", exact: true })
    .click();
  const popup = await popupPromise;
  await popup.waitForURL("**/popout/agents-grid?*");
  expect(popup.url()).toContain("renderer=dom");
  await expect(popup.getByRole("button", { name: "Waiting one 터미널 미리보기" })).toBeVisible();
  await expect(popup.locator(".xterm-rows")).toBeVisible();
  await expect(popup.getByRole("button", { name: /알림 \d+개/ })).toHaveCount(0);
  await popup.close();
  await tile.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator('[data-pane-target^="agent:"][data-active]')).toContainText("Waiting one");
  expect(page.url()).toContain("gateway=");
  expect(page.url()).toContain("renderer=dom");
});

test("snooze survives reload without accepting the pending request", async ({ page, stack }) => {
  const id = await stack.waitingAgent();
  await page.goto(`/agents?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const list = page.locator("[data-agent-list]");
  const current = list
    .locator('section > [data-state="waiting"]')
    .filter({ has: page.getByText("Waiting one", { exact: true }) });
  const menu = current.getByRole("button", { name: "Waiting one 메뉴", exact: true });
  const resume = list.getByRole("button", { name: "정렬 재개", exact: true });
  await menu.click();
  await page.getByRole("menuitem", { name: "30분 미루기", exact: true }).click();
  await expect(current).toContainText("까지 미룸");
  await resume.click();
  const deferred = list.locator('section[aria-label="미룬 작업"]').getByRole("button", { name: "Waiting one 메뉴" });
  await expect(deferred).toBeVisible();
  await page.reload();
  await expect(deferred).toBeVisible();
  expect((await stack.rpc("agents.get", { id })).state).toBe("waiting");
  await deferred.click();
  await page.getByRole("menuitem", { name: "미루기 해제", exact: true }).click();
  await expect(current).toBeVisible();
  await expect(current).not.toContainText("까지 미룸");
  await resume.click();
  await expect(
    list.locator('section[aria-label="답할 일"]').getByRole("button", { name: "Waiting one 메뉴" }),
  ).toBeVisible();
  await page.keyboard.press("Control+Shift+J");
  await expect(page.locator(`[data-pane-target="agent:${id}"][data-active]`)).toBeVisible();
});
