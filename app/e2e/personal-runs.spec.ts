import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import type { RunDef, RunOwner } from "../src/rpc/gen/rpc";
import { expect, type Stack, test } from "./support";

test.use({ runtimeEnabled: true });

const PERSONAL: RunOwner = { kind: "personal" };

const list = (page: Page) => page.getByRole("complementary", { name: "목록" });
/** One row by its owner, group and ID: a name alone may stand in two rows. */
const row = (page: Page, key: string) => list(page).locator(`[data-run-row="${key}"]`);
const pane = (page: Page, runId: string) => page.locator(`[data-pane-target="run:${runId}"]`);
const line = (page: Page, runId: string, text: string) =>
  pane(page, runId).getByRole("log", { name: "로그 줄" }).getByText(text, { exact: true });

async function openRuns(page: Page, stack: Stack) {
  await page.setViewportSize({ width: 1440, height: 980 });
  await page.goto(`/runs?gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await expect(page.getByText("데몬 연결됨", { exact: true })).toBeVisible();
}

/** A folder of the user's that belongs to no project. */
function folder(stack: Stack, name: string) {
  const path = join(stack.home, name);
  mkdirSync(path);
  return path;
}

const step = { env: {}, target: "linux" as const, worktree: null, secrets: [] };
const task = (id: string, command: string, cwd: string, dependsOn: string[] = []): RunDef => ({
  kind: "task",
  id,
  command,
  cwd,
  dependsOn,
  ...step,
});
/** Says who it is, then listens on the port Devbox gives it. */
const web = (says: string, cwd: string | null): RunDef => ({
  kind: "service",
  id: "web",
  command: `echo ${says}; exec python3 -m http.server $DEVBOX_PORT --bind 127.0.0.1`,
  cwd,
  dependsOn: [],
  ...step,
  restart: "no",
  restartSec: 1,
  startLimit: { burst: 3, intervalSec: 60 },
  portsHint: [],
  readyTimeoutSec: 10,
});

const define = (stack: Stack, owner: RunOwner, def: RunDef) =>
  stack.rpc("runtime.define", { owner, saveTo: "thisPc", def });
const latest = async (stack: Stack, owner: RunOwner, id: string) =>
  (await stack.rpc("runtime.list", { owner, cursor: null })).runs.find((run) => run.defId === id);

/** The window a personal definition is added in. It asks first where the work is kept. */
async function addPersonal(page: Page) {
  await page.getByRole("button", { name: "작업 추가 ▾" }).click();
  await page.getByRole("menuitem", { name: "직접 추가" }).click();
  const place = page.getByRole("dialog", { name: "작업을 둘 곳" });
  await expect(place.getByRole("combobox", { name: "작업을 둘 곳" })).toHaveValue("personal");
  await place.getByRole("button", { name: "계속" }).click();
  return page.getByRole("dialog", { name: /^개인 작업 (추가|수정)$/ });
}

test("with no project, a personal task is added and run, and stays where it was after a reload", async ({
  page,
  stack,
}) => {
  const tools = folder(stack, "tools");
  await openRuns(page, stack);
  expect((await stack.rpc("projects.list", {})).items).toEqual([]);

  const dialog = await addPersonal(page);
  await dialog.getByLabel("작업 이름 (식별자)").fill("where");
  await dialog.getByRole("textbox", { name: "명령", exact: true }).fill('echo "started in $PWD"');
  await dialog.getByRole("button", { name: "폴더 선택…" }).click();
  const chooser = page.getByRole("dialog", { name: "폴더 선택" });
  await chooser.getByLabel("폴더", { exact: true }).fill(tools);
  await chooser.getByRole("button", { name: "선택", exact: true }).click();
  await expect(dialog.getByRole("group", { name: "실행 폴더" })).toContainText(tools);
  await dialog.getByRole("button", { name: "저장", exact: true }).click();
  await expect(dialog.getByText("저장했습니다.")).toBeVisible();
  await dialog.getByRole("button", { name: "닫기", exact: true }).click();

  const where = row(page, "personal/task/where");
  await where.getByRole("button", { name: "where 시작", exact: true }).click();
  await expect(where).toContainText("개인 · 이 PC · 완료 · 종료 코드 0 · 재시작 0회");
  const run = (await latest(stack, PERSONAL, "where"))!;
  await expect(line(page, run.id, `started in ${tools}`)).toBeVisible();

  // One click shows a run in a tab that the next one takes over; two keep it.
  await where.getByRole("button", { name: "where 로그", exact: true }).dblclick();
  const said = await where.innerText();
  await page.reload();
  await expect(page.getByText("데몬 연결됨", { exact: true })).toBeVisible();
  await expect(line(page, run.id, `started in ${tools}`)).toBeVisible();
  await expect(pane(page, run.id).getByRole("heading", { name: "where", exact: true })).toBeVisible();
  await expect(where).toBeVisible();
  await expect.poll(() => where.innerText()).toBe(said);
  await expect(where.getByRole("button", { name: "where 로그", exact: true })).toHaveAttribute("aria-pressed", "true");
  expect((await stack.rpc("runtime.runs", { owner: PERSONAL, projectId: null, limit: 10 })).items).toHaveLength(1);
});

test("a personal service outlives the project that has one of the same name", async ({ page, stack }) => {
  const id = await stack.gammaProjectId();
  const gamma: RunOwner = { kind: "project", id };
  await define(stack, gamma, web("from-gamma", null));
  // In the project's own folder: whose it is, and not where it runs, decides.
  await define(stack, PERSONAL, web("from-personal", join(stack.home, "projects/gamma")));
  await openRuns(page, stack);

  const theirs = row(page, `project:${id}/service/web`);
  const mine = row(page, "personal/service/web");
  const ready = (label: string) => `${label} · 이 PC · 실행 중 · 준비됨`;
  const listening = (label: string, port: number | null) => `${ready(label)} · 포트 ${port} · 재시작 0회`;
  const start = async (service: Locator, owner: RunOwner, label: string) => {
    const button = service.getByRole("button", { name: `web · ${label} 시작`, exact: true });
    await expect(button).toBeVisible();
    await button.click();
    // Without port hints the service can be ready before the next scan sees its listener.
    await expect(service).toContainText(ready(label));
    const run = (await latest(stack, owner, "web"))!;
    expect(run.projectId).toBe(owner.kind === "project" ? owner.id : null);
    expect(run.port).toBeGreaterThan(0);
    await expect(service).toContainText(`실행 ${run.id.slice(0, 8)}`);
    await expect(service).toContainText(listening(label, run.port));
    return run;
  };

  const other = await start(theirs, gamma, "gamma");
  const run = await start(mine, PERSONAL, "개인");
  expect(run.id).not.toBe(other.id);
  expect(run.port).not.toBe(other.port);
  await expect(line(page, run.id, "from-personal")).toBeVisible();
  await expect(line(page, run.id, "from-gamma")).toHaveCount(0);

  await theirs.getByRole("button", { name: "web · gamma 중지", exact: true }).click();
  await expect(theirs.getByRole("button", { name: "web · gamma 시작", exact: true })).toBeVisible();
  const shown = (await stack.rpc("runtime.list", { owner: gamma, cursor: null })).defs[0]!;
  await stack.rpc("runtime.undefine", { owner: gamma, id: "web", expected: shown });
  await stack.rpc("projects.remove", { id });
  await expect(theirs).toHaveCount(0);

  // Alone with its name now, so its buttons no longer say whose it is.
  const stop = mine.getByRole("button", { name: "web 중지", exact: true });
  await expect(stop).toBeVisible();
  await expect(mine).toContainText(listening("개인", run.port));
  expect((await stack.rpc("projects.list", {})).items).toEqual([]);
  expect(await latest(stack, PERSONAL, "web")).toMatchObject({ id: run.id, state: "running", pid: run.pid });
  expect((await fetch(`http://127.0.0.1:${run.port}/initial.txt`)).status).toBe(200);
  await stop.click();
  await expect(mine.getByRole("button", { name: "web 시작", exact: true })).toBeVisible();
  expect((await latest(stack, PERSONAL, "web"))?.state).toBe("stopped");
});

test("a personal schedule is used once it is confirmed, and again after a step of it changed", async ({
  page,
  stack,
}) => {
  const work = folder(stack, "work");
  await define(stack, PERSONAL, task("prepare", "echo prepare", work));
  await define(stack, PERSONAL, task("backup", "echo backup", work, ["prepare"]));
  await openRuns(page, stack);

  // Half a year off: nothing falls due while this runs.
  const month = ((new Date().getMonth() + 6) % 12) + 1;
  const next = `${month}월 15일 09:00`;
  const dialog = await addPersonal(page);
  await dialog.getByLabel("작업 이름 (식별자)").fill("half-yearly");
  await dialog.getByLabel("종류").selectOption("schedule");
  await dialog.getByLabel("예약할 작업").selectOption("backup");
  await dialog.getByLabel("예약 식").fill(`0 9 15 ${month} *`);
  await dialog.getByRole("button", { name: "저장", exact: true }).click();

  // Saving runs nothing yet: this window shows what would run, in its order.
  const review = page.getByRole("dialog", { name: "예약 사용" });
  const steps = review.getByRole("region", { name: "실행 순서" });
  await expect(steps.getByRole("heading", { level: 4 })).toHaveText(["작업 · prepare", "작업 · backup"]);
  await expect(steps.getByText("echo prepare", { exact: true })).toBeVisible();
  await review.getByRole("button", { name: "닫기", exact: true }).click();
  const schedule = row(page, "personal/schedule/half-yearly");
  await expect(schedule).toContainText("개인 · 이 PC · 작업 backup · 사용 안 함");
  await schedule.getByRole("button", { name: "half-yearly 더 보기", exact: true }).click();
  await page.getByRole("menuitem", { name: "예약 사용…", exact: true }).click();
  await expect(steps.getByText("echo prepare", { exact: true })).toBeVisible();
  await review.getByRole("button", { name: "예약 사용", exact: true }).click();
  await expect(review).toBeHidden();
  await expect(schedule).toContainText(`개인 · 이 PC · 작업 backup · 다음 ${next} · 최근 없음`);

  await row(page, "personal/task/prepare").getByRole("button", { name: "prepare 더 보기", exact: true }).click();
  await page.getByRole("menuitem", { name: "수정", exact: true }).click();
  await dialog.getByRole("textbox", { name: "명령", exact: true }).fill("echo prepare more");
  await dialog.getByRole("button", { name: "저장", exact: true }).click();
  await expect(dialog).toContainText("이 변경을 확인할 때까지 실행하지 않는 예약: ‘half-yearly’.");
  await dialog.getByRole("button", { name: "닫기", exact: true }).click();
  await expect(schedule).toContainText("개인 · 이 PC · 작업 backup · 내용이 바뀌어 실행하지 않음 · 최근 없음");
  await expect(schedule).not.toContainText(next);

  await schedule.getByRole("button", { name: "half-yearly 확인하기", exact: true }).click();
  await expect(steps.getByText("echo prepare more", { exact: true })).toBeVisible();
  await review.getByRole("button", { name: "예약 사용", exact: true }).click();
  await expect(review).toBeHidden();
  await expect(schedule).toContainText(`개인 · 이 PC · 작업 backup · 다음 ${next} · 최근 없음`);
  await expect(schedule.getByRole("button", { name: "half-yearly 확인하기", exact: true })).toHaveCount(0);

  // What the schedule runs cannot be taken away from under it.
  await row(page, "personal/task/backup").getByRole("button", { name: "backup 더 보기", exact: true }).click();
  await page.getByRole("menuitem", { name: "삭제", exact: true }).click();
  const refused = page.getByRole("dialog", { name: "작업 정의 삭제" });
  await expect(refused).toContainText("먼저 바꾸거나 삭제해 주세요: 예약 ‘half-yearly’.");
  await expect(refused.getByRole("button")).toHaveText(["닫기"]);
  expect((await stack.rpc("runtime.runs", { owner: PERSONAL, projectId: null, limit: 10 })).items).toEqual([]);
});
