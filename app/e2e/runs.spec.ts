import { expect, test } from "./support";

test.use({ runtimeEnabled: true });

test("define and run an echo task, then reload its earlier log and panel without starting anything", async ({
  page,
  stack,
}) => {
  const projectId = await stack.gammaProjectId();
  await page.setViewportSize({ width: 1440, height: 980 });
  await page.addInitScript((id) => {
    localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 }));
    // Reset the global default on reload, leaving the project's saved choice alone.
    localStorage.setItem("devbox.layout", JSON.stringify({ state: { bottomOpen: true }, version: 0 }));
  }, projectId);
  await page.goto(`/runs?gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  const panel = page.getByRole("region", { name: "하단 패널" });
  await expect(panel.getByRole("button", { name: "새 하단 터미널 열기" })).toBeVisible();
  const problems = panel.getByRole("tab", { name: "문제" });
  await problems.click();
  await page.getByRole("button", { name: "작업 추가 ▾" }).click();
  await page.getByRole("menuitem", { name: "직접 추가" }).click();
  await page.getByLabel("작업 이름 (식별자)").fill("owned-echo");
  await page.getByRole("textbox", { name: "명령", exact: true }).fill("echo owned-e2e-line");
  await page.getByRole("button", { name: "저장", exact: true }).click();
  await expect(page.getByRole("heading", { name: "작업 수정" })).toBeVisible();
  await page.getByRole("button", { name: "닫기", exact: true }).last().click();
  await page.getByRole("button", { name: "owned-echo 시작", exact: true }).click();
  await expect(page.getByText("owned-e2e-line", { exact: true })).toBeVisible();
  await expect(page.getByText("완료 · 종료 코드 0", { exact: true })).toBeVisible();
  const list = await stack.rpc("runtime.list", { projectId, cursor: null });
  const first = list.runs.find((run) => run.defId === "owned-echo")!;
  expect(first.exit?.code).toBe(0);
  const second = await stack.rpc("runtime.start", { projectId, id: "owned-echo", worktree: null });
  expect(second.id).not.toBe(first.id);
  await expect.poll(async () => (await stack.rpc("runtime.get", { runId: second.id })).run.exit?.code).toBe(0);
  const picker = page.getByRole("combobox", { name: "지난 실행" });
  await picker.selectOption(second.id);
  await expect(page.getByText(second.id, { exact: true })).toBeVisible();
  await picker.selectOption(first.id);
  await expect(page.getByText(first.id, { exact: true })).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(
        (id) => JSON.parse(localStorage.getItem("devbox.workspace.v1.run." + id) ?? "null")?.data?.runId,
        projectId,
      ),
    )
    .toBe(first.id);
  await page.reload();
  await expect(picker).toHaveValue(first.id);
  await expect(page.getByText("owned-e2e-line", { exact: true })).toBeVisible();
  await expect(problems).toHaveAttribute("aria-selected", "true");
  const history = await stack.rpc("runtime.runs", { projectId, limit: 100 });
  expect(history.items.filter((run) => run.defId === "owned-echo")).toHaveLength(2);
  expect((await stack.rpc("terminal.list", { projectId })).items).toHaveLength(0);
});

test("start owned HTTP service, show port, stop and undo with the same run ID", async ({ page, stack }) => {
  const projectId = await stack.gammaProjectId();
  await stack.rpc("runtime.define", {
    projectId,
    saveTo: "thisPc",
    def: {
      kind: "service",
      id: "owned-http",
      command: "python3 -m http.server $DEVBOX_PORT --bind 127.0.0.1",
      cwd: null,
      env: {},
      target: "linux",
      dependsOn: [],
      worktree: null,
      secrets: [],
      restart: "no",
      restartSec: 1,
      startLimit: { burst: 3, intervalSec: 60 },
      portsHint: [],
      readyTimeoutSec: 10,
    },
  });
  await page.addInitScript(
    (id) => localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 })),
    projectId,
  );
  await page.goto(`/runs?gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await page.getByRole("button", { name: "owned-http 시작" }).click();
  await expect(page.getByRole("button", { name: /포트 \d+ 브라우저로 열기/ })).toBeVisible();
  const before = (await stack.rpc("runtime.list", { projectId, cursor: null })).runs.find(
    (run) => run.defId === "owned-http",
  )!;
  expect(before.id).toBeTruthy();
  await page.getByRole("button", { name: "owned-http 중지" }).click();
  await page.getByRole("button", { name: "되돌리기", exact: true }).click();
  await expect(page.getByText("owned-http 다시 시작됨", { exact: true })).toBeVisible();
  const after = await stack.rpc("runtime.get", { runId: before.id });
  expect(after.run.id).toBe(before.id);
  expect(after.run.state).toBe("running");
});
