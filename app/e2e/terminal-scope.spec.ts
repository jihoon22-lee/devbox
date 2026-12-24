import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, type Stack, test } from "./support";

const pane = (page: Page, id: string) => page.locator(`[data-workbench] [data-terminal-session="${id}"]`);
const row = (page: Page, id: string) => page.locator(`[data-terminal-list-session="${id}"]`);
const shells = async (stack: Stack) => (await stack.rpc("terminal.list", { projectId: null })).items;
const ids = async (stack: Stack) => (await shells(stack)).map((session) => session.id).toSorted();

function tmux(stack: Stack, ...args: string[]) {
  const options = { env: stack.env, encoding: "utf8" as const, timeout: 5000 };
  return execFileSync(stack.tmux.binary, ["-L", `devbox-${stack.instance}`, ...args], options).trim();
}
const panePid = (stack: Stack, id: string) => tmux(stack, "display-message", "-p", "-t", `=${id}:`, "#{pane_pid}");
/** The attach clients of one session. A second attach shows as another process. */
const clients = (stack: Stack, id: string) => tmux(stack, "list-clients", "-t", `=${id}`, "-F", "#{client_pid}");

async function open(page: Page, stack: Stack, path = "/terminal") {
  await page.goto(`${path}?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
}

/** Runs `action` and returns the one shell it added. */
async function added(stack: Stack, action: () => Promise<unknown>) {
  const before = await ids(stack);
  await action();
  let fresh: string[] = [];
  await expect
    .poll(async () => {
      fresh = (await ids(stack)).filter((id) => !before.includes(id));
      return fresh.length;
    })
    .toBe(1);
  return fresh[0] as string;
}

/** The pane is attached and has the keyboard. Never clicks, so a lost focus shows. */
async function ready(page: Page, id: string) {
  const shown = pane(page, id);
  await expect(shown.locator(".xterm-rows")).toBeVisible();
  await expect(shown.getByRole("status")).toHaveCount(0);
  await expect(shown.locator(".xterm-helper-textarea")).toBeFocused();
}

let answers = 0;
/** Types into whatever has the keyboard and returns the shell that ran it: its `$$` and `pwd`. */
async function ask(page: Page, stack: Stack) {
  answers += 1;
  const file = join(stack.home, `answer-${answers}`);
  await page.keyboard.type(`printf '%s\\n' "$$" "$(pwd)" > '${file}.part' && mv '${file}.part' '${file}'\n`);
  await expect.poll(() => existsSync(file)).toBe(true);
  const [pid, cwd] = readFileSync(file, "utf8").split("\n");
  return { pid, cwd };
}

/** The shell in the pane answers, and it is the process tmux has for that session. */
async function folderOf(page: Page, stack: Stack, id: string) {
  await ready(page, id);
  const answer = await ask(page, stack);
  expect(answer.pid).toBe(panePid(stack, id));
  return answer.cwd;
}

async function chooseScope(page: Page, name: string) {
  await page.keyboard.press("Control+Shift+O");
  const dialog = page.getByRole("dialog", { name: "프로젝트", exact: true });
  await dialog.getByRole("combobox", { name: "프로젝트 검색" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "프로젝트 전환" })).toHaveText(name);
}

const newTerminal = (page: Page) => page.getByRole("button", { name: "새 터미널", exact: true }).click();

test("leaving a project keeps its shell and opens a personal one", async ({ page, stack }) => {
  test.slow();
  const gamma = await stack.gammaProjectId();
  const repository = join(stack.home, "projects/gamma");
  await open(page, stack);
  await chooseScope(page, "gamma");
  const project = await added(stack, () => newTerminal(page));
  expect(await folderOf(page, stack, project)).toBe(realpathSync(repository));
  const pid = panePid(stack, project);

  await page.reload();
  await ready(page, project);
  const screen = pane(page, project).locator(".xterm");
  await screen.evaluate((element) => element.setAttribute("data-e2e-mounted", "before"));
  await expect.poll(() => clients(stack, project)).toMatch(/^\d+$/);
  const client = clients(stack, project);
  await page.keyboard.press("Control+Shift+O");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "프로젝트 전환" })).toHaveText("전체");
  // The same screen on the same attach client: switching did not attach the shell again.
  await expect(pane(page, project).locator(".xterm")).toHaveAttribute("data-e2e-mounted", "before");
  await ready(page, project);
  expect((await ask(page, stack)).pid).toBe(pid);
  expect(clients(stack, project)).toBe(client);

  const personal = await added(stack, async () => {
    await page.getByRole("button", { name: "새 터미널 메뉴" }).click();
    await page.getByRole("menuitem", { name: "홈에서 열기" }).click();
  });
  expect(await folderOf(page, stack, personal)).toBe(realpathSync(stack.home));
  await row(page, project).getByRole("button").first().click();
  await ready(page, project);
  expect((await ask(page, stack)).pid).toBe(pid);

  const onlyPersonalIsUnlinked = async () => {
    await chooseScope(page, "미연결");
    await expect(row(page, personal)).toHaveCount(1);
    await expect(page.locator("[data-terminal-list-session]")).toHaveCount(1);
  };
  const eachOnce = async () => {
    await chooseScope(page, "전체");
    await expect(row(page, project)).toHaveCount(1);
    await expect(row(page, personal)).toHaveCount(1);
    await expect(page.locator("[data-terminal-list-session]")).toHaveCount(2);
    const links = (await shells(stack)).map((session) => [session.id, session.projectId ?? null, session.alive]);
    expect(links.toSorted()).toEqual(
      [
        [project, gamma, true],
        [personal, null, true],
      ].toSorted(),
    );
    // Rows alone would not show a shell that a restore put in two tabs or panes.
    const tabs = page.locator("[data-workbench]").getByRole("tab");
    await expect(tabs).toHaveCount(2);
    const panes = page.locator("[data-workbench] [data-terminal-session]");
    const shown: (string | null)[] = [];
    for (const tab of await tabs.all()) {
      await tab.click();
      await expect(tab).toHaveAttribute("aria-selected", "true");
      await expect(panes.first()).toBeVisible();
      shown.push(...(await panes.evaluateAll((all) => all.map((one) => one.getAttribute("data-terminal-session")))));
    }
    expect(shown.toSorted()).toEqual([project, personal].toSorted());
  };
  // A scope that leaves the project shell out of the list touches neither its pane nor its attachment.
  await screen.evaluate((element) => element.setAttribute("data-e2e-mounted", "scoped"));
  const attached = clients(stack, project);
  await onlyPersonalIsUnlinked();
  await expect(pane(page, project).locator(".xterm")).toHaveAttribute("data-e2e-mounted", "scoped");
  await ready(page, project);
  expect(clients(stack, project)).toBe(attached);
  await page.reload();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await eachOnce();
  await stack.stopDaemon();
  // Seen first, so that what is checked next is not the screen from before the stop.
  await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
  await stack.startDaemon();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await eachOnce();
  await onlyPersonalIsUnlinked();
  expect(panePid(stack, project)).toBe(pid);
  // The fixture's tmux wrapper left nothing in the folder the shell was created in.
  expect(execFileSync("git", ["-C", repository, "status", "--porcelain"], { env: stack.env, encoding: "utf8" })).toBe(
    "",
  );
});

test("a new shell follows cd and refuses a removed folder", async ({ page, stack }) => {
  test.slow();
  const folder = join(stack.home, "work 한글");
  mkdirSync(folder);
  await open(page, stack);
  const first = await added(stack, () => newTerminal(page));
  await ready(page, first);
  await page.keyboard.type("cd work*\n");
  expect((await ask(page, stack)).cwd).toBe(realpathSync(folder));
  const second = await added(stack, () => page.keyboard.press("Control+Shift+T"));
  expect(await folderOf(page, stack, second)).toBe(realpathSync(folder));

  const removed = realpathSync(folder);
  rmSync(folder, { recursive: true });
  const before = await ids(stack);
  const dialog = page.getByRole("dialog", { name: "폴더 다시 선택" });
  // Refused from the title bar button first: only a browser shows that the button keeps the focus.
  // The test's own tmux server is paused so that the screen is drawn while the creation is busy;
  // a quick refusal would arrive before the browser takes the focus from a disabled button.
  const server = Number(tmux(stack, "display-message", "-p", "#{pid}"));
  process.kill(server, "SIGSTOP");
  try {
    await newTerminal(page);
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  } finally {
    process.kill(server, "SIGCONT");
  }
  await expect(dialog).toContainText(removed);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "새 터미널", exact: true })).toBeFocused();
  await page.keyboard.press("Control+Shift+T");
  await expect(dialog).toContainText(removed);
  expect(await ids(stack)).toEqual(before);
  await dialog.getByRole("button", { name: stack.home, exact: true }).click();
  const third = await added(stack, () => dialog.getByRole("button", { name: "새 터미널 열기" }).click());
  // No click after the dialog: the new shell has the keyboard.
  expect(await folderOf(page, stack, third)).toBe(realpathSync(stack.home));
});

test("a new terminal opened from another section takes the keyboard", async ({ page, stack }) => {
  await open(page, stack, "/agents");
  const fromTitle = await added(stack, () => newTerminal(page));
  expect(await folderOf(page, stack, fromTitle)).toBe(realpathSync(stack.home));
  await page.keyboard.press("Control+1");
  await expect(page).toHaveURL(/\/agents/);
  const fromKey = await added(stack, () => page.keyboard.press("Control+Shift+T"));
  expect(await folderOf(page, stack, fromKey)).toBe(realpathSync(stack.home));
});

test("changing the link keeps the process", async ({ page, stack }) => {
  const gamma = await stack.gammaProjectId();
  await open(page, stack);
  const id = await added(stack, () => newTerminal(page));
  const folder = await folderOf(page, stack, id);
  const pid = panePid(stack, id);
  await pane(page, id)
    .locator(".xterm")
    .evaluate((element) => element.setAttribute("data-e2e-mounted", "before"));
  await row(page, id)
    .getByRole("button", { name: / 메뉴$/ })
    .click();
  await page.getByRole("menuitem", { name: "프로젝트 연결 바꾸기…" }).click();
  const dialog = page.getByRole("dialog", { name: "프로젝트 연결 바꾸기" });
  await dialog.getByRole("radio", { name: "gamma" }).check();
  await dialog.getByRole("button", { name: "프로젝트 연결 바꾸기" }).click();
  await expect(dialog).toBeHidden();
  await expect(row(page, id)).toContainText("gamma");
  expect((await shells(stack)).map((session) => [session.id, session.projectId])).toEqual([[id, gamma]]);
  await expect(pane(page, id).locator(".xterm")).toHaveAttribute("data-e2e-mounted", "before");
  await pane(page, id).click();
  expect(await ask(page, stack)).toEqual({ pid, cwd: folder });
});

test("a popout opens its folder in the main window", async ({ page, stack }) => {
  const folder = join(stack.home, "work 한글");
  mkdirSync(folder);
  await open(page, stack);
  const id = await added(stack, () => newTerminal(page));
  await ready(page, id);
  await page.keyboard.type("cd work*\n");
  expect((await ask(page, stack)).cwd).toBe(realpathSync(folder));
  await row(page, id)
    .getByRole("button", { name: / 메뉴$/ })
    .click();
  const popupPromise = page.waitForEvent("popup");
  await page.getByRole("menuitem", { name: "새 창으로" }).click();
  const popup = await popupPromise;
  await popup.waitForURL(`**/popout/terminal/${id}?*`);
  await expect(popup.locator(".xterm-rows")).toBeVisible();
  await expect(popup.getByRole("status")).toHaveCount(0);
  await expect(popup.locator(".xterm-helper-textarea")).toBeFocused();
  // Away from the terminal, so the main window has to bring the new shell into view.
  await page.keyboard.press("Control+1");
  await expect(page).toHaveURL(/\/agents/);
  const fresh = await added(stack, () => popup.keyboard.press("Control+Shift+T"));
  expect(await folderOf(page, stack, fresh)).toBe(realpathSync(folder));
  await popup.close();
});
