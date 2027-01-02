import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./support";

test("two registered repositories prepare separate owned tools and group deletion preserves both", async ({
  page,
  stack,
}) => {
  const path = join(stack.home, "projects/beta");
  const git = (args: string[]) =>
    execFileSync("git", ["-C", path, "-c", "core.hooksPath=/dev/null", ...args], {
      env: { PATH: process.env.PATH, HOME: stack.home, GIT_CONFIG_NOSYSTEM: "1" },
      timeout: 5000,
      stdio: "pipe",
    });
  git(["init", "--template=", "-b", "main"]);
  git(["commit", "-qm", "fixture", "--allow-empty"]);
  const beta = (await stack.rpc("projects.add", { path })).id;
  const gamma = await stack.gammaProjectId();
  const id = randomUUID();
  const saved = await stack.rpc("workspaces.save", {
    id,
    expect: 0,
    name: "연동",
    plan: [{ text: "통합 확인", done: false }],
    members: [gamma, beta].map((projectId, i) => ({
      projectId,
      role: i ? "화면" : "서버",
      mode: "cli" as const,
      profile: "fake",
      baseBranch: "main",
      task: null,
    })),
  });
  expect(saved.members.every((m) => !m.request && !m.task)).toBe(true);
  await stack.agentsPage(page);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("공동 작업 공간").click();
  await button("연동 열기").click();
  for (const name of ["gamma", "beta"]) await page.getByRole("checkbox", { name: name + " 준비", exact: true }).check();
  await button("선택한 프로젝트 준비").click();
  const confirm = page.getByRole("dialog", { name: "프로젝트 준비 확인" });
  await expect(confirm).toContainText("gamma");
  await expect(confirm).toContainText("beta");
  expect((await stack.rpc("agents.list", { includeClosedHours: 24 })).items).toHaveLength(0);
  await button("작업 폴더 만들고 도구 시작").click();
  await expect
    .poll(
      async () =>
        (await stack.rpc("agents.list", { includeClosedHours: 24 })).items.filter((t) => t.state === "waiting").length,
      { timeout: 25000 },
    )
    .toBe(2);
  const tasks = (await stack.rpc("agents.list", { includeClosedHours: 24 })).items;
  const state = await stack.rpc("workspaces.status", { id });
  expect(tasks).toHaveLength(2);
  expect(new Set(tasks.map((t) => t.workdir)).size).toBe(2);
  for (const member of state.workspace.members) {
    const task = tasks.find((t) => t.id === member.task);
    expect(task?.projectId).toBe(member.projectId);
    expect(task?.prompt).toBe("");
    expect(task?.location).toBe("worktree");
  }
  const dir = tasks[0]!.workdir;
  expect(dir.startsWith(stack.home + "/")).toBe(true);
  const dirty = join(dir, "owned-file");
  writeFileSync(dirty, "keep", { flag: "wx" });
  await button("공간 삭제").click();
  await button("공간만 삭제").click();
  await expect.poll(async () => (await stack.rpc("workspaces.list", {})).items).toHaveLength(0);
  expect((await stack.rpc("agents.list", { includeClosedHours: 24 })).items).toHaveLength(2);
  for (const t of tasks) expect(existsSync(join(t.workdir, ".git"))).toBe(true);
  expect(readFileSync(dirty, "utf8")).toBe("keep");
});
