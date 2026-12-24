import { execFileSync } from "node:child_process";
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { decodeFrame } from "../src/rpc/frame";
import { expect, type Stack, test } from "./support";

async function open(page: Page, stack: Stack, path: string) {
  // A real tool's CLI may be installed on this PC: the form must start with the fixture's.
  await page.addInitScript(() => localStorage.setItem("devbox.lastProfile", "fake"));
  await page.goto(
    `${path}${path.includes("?") ? "&" : "?"}gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`,
  );
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
}

const startDialog = (page: Page) => page.getByRole("dialog", { name: "새 에이전트 작업", exact: true });
const detail = (page: Page) => page.getByRole("article", { name: "에이전트 작업 상세" });
const tasks = async (stack: Stack) => (await stack.rpc("agents.list", { includeClosedHours: 24 })).items;
const task = (stack: Stack, id: string) => stack.rpc("agents.get", { id });
const projects = async (stack: Stack) => (await stack.rpc("projects.list", {})).items;
/** The task of the pane in front. */
const selected = async (page: Page) => {
  const pane = page.locator('[data-pane-target^="agent:"][data-active]');
  return (await pane.getAttribute("data-pane-target"))?.slice("agent:".length) as string;
};

/**
 * These tools hold no conversation. One without hooks gets [터미널] by itself; one that looks like Claude Code has
 * [대화] chosen, cannot start so, and is told by hand.
 */
const terminalWay = (page: Page) => startDialog(page).getByRole("radio", { name: "터미널", exact: true });

async function openStart(page: Page) {
  await page.keyboard.press("Control+Shift+N");
  const instruction = startDialog(page).getByLabel("지시문", { exact: true });
  await expect(instruction).toBeFocused();
  await terminalWay(page).check();
  // Typing goes on where the dialog opened.
  await instruction.focus();
  return startDialog(page);
}

async function chooseTool(page: Page, label: string) {
  await startDialog(page).getByRole("combobox", { name: "도구", exact: true }).click();
  await page.getByRole("option", { name: label, exact: true }).click();
}

async function chooseFolder(page: Page, path: string) {
  await startDialog(page).getByRole("radio", { name: "폴더 선택", exact: true }).check();
  await startDialog(page).getByRole("button", { name: "폴더 바꾸기", exact: true }).click();
  const chooser = page.getByRole("dialog", { name: "폴더 선택", exact: true });
  await chooser.getByRole("textbox").fill(path);
  await chooser.getByRole("button", { name: "선택", exact: true }).click();
  await expect(chooser).toBeHidden();
}

async function menu(page: Page, item: string) {
  await detail(page).getByRole("button", { name: "더 보기" }).click();
  await page.getByRole("menuitem", { name: item, exact: true }).click();
}

/** A new shell in the terminal section that has moved into `folder`. */
async function shellIn(page: Page, stack: Stack, folder: string) {
  const sessions = async () => (await stack.rpc("terminal.list", { projectId: null })).items.map((one) => one.id);
  const before = await sessions();
  await page.getByRole("button", { name: "새 터미널", exact: true }).click();
  // By its id: a task's shell may already be on the screen, and typing there would answer its tool.
  let fresh: string | undefined;
  await expect.poll(async () => (fresh = (await sessions()).find((id) => !before.includes(id)))).toBeDefined();
  const shown = page.locator(`[data-workbench] [data-terminal-session="${fresh}"]`);
  // Drawn first: before that there is no status to wait out, and keys typed while attaching are dropped.
  await expect(shown.locator(".xterm-rows")).toBeVisible();
  await expect(shown.getByRole("status")).toHaveCount(0);
  await expect(shown.locator(".xterm-helper-textarea")).toBeFocused();
  const moved = join(stack.home, "shell-moved");
  rmSync(moved, { force: true });
  await page.keyboard.type(`cd '${folder}' && touch '${moved}'\n`);
  await expect.poll(() => existsSync(moved)).toBe(true);
  return fresh as string;
}

/** Profiles of this spec's own tools. The daemon reads them when it starts. */
async function addTools(stack: Stack, scripts: Record<string, { hooks: string; script?: string }>) {
  const config = join(stack.env.XDG_CONFIG_HOME as string, "devbox", "config.toml");
  for (const [id, { hooks, script }] of Object.entries(scripts)) {
    let command = `devbox-e2e-no-such-tool`;
    if (script !== undefined) {
      const file = join(stack.home, `${id}.sh`);
      writeFileSync(file, script);
      command = `bash '${file}'`;
    }
    appendFileSync(
      config,
      `\n[[agents.profiles]]\nid="${id}"\nlabel="${id}"\ncommand=${JSON.stringify(command)}\nhooks="${hooks}"\n`,
    );
  }
  await stack.stopDaemon();
  await stack.startDaemon();
}

test("a task starts in a plain folder without a project", async ({ page, stack }) => {
  test.slow();
  const folder = join(stack.home, "plain");
  mkdirSync(folder);
  writeFileSync(join(folder, "memo.txt"), "kept text\n");
  await open(page, stack, "/terminal");
  await shellIn(page, stack, folder);
  expect(await projects(stack)).toEqual([]);
  expect(existsSync(join(folder, ".git"))).toBe(false);

  const dialog = await openStart(page);
  await expect(dialog.getByRole("radio", { name: "폴더 선택", exact: true })).toBeChecked();
  await expect(dialog.getByTitle(realpathSync(folder))).toHaveText("~/plain");
  await page.keyboard.type("Tidy the memo\nKeep its headings");
  await page.keyboard.press("Control+Enter");
  await expect(detail(page)).toContainText("Tidy the memo");
  const id = await selected(page);
  expect(await task(stack, id)).toMatchObject({
    title: "Tidy the memo",
    location: "directory",
    projectId: null,
    workdir: realpathSync(folder),
  });
  // Starting a task changes no section: the list of agents is asked for.
  await page.keyboard.press("Control+1");
  const row = page
    .getByRole("complementary", { name: "목록" })
    .getByRole("button")
    .filter({ has: page.getByText("Tidy the memo", { exact: true }) });
  await expect(row).toContainText("~/plain");
  await expect.poll(async () => (await task(stack, id)).state).toBe("waiting");
  expect(await projects(stack)).toEqual([]);
  expect(existsSync(join(folder, ".git"))).toBe(false);

  await detail(page).getByRole("tab", { name: "파일", exact: true }).click();
  await detail(page).getByRole("button", { name: "memo.txt", exact: true }).click();
  await expect(detail(page).getByRole("tabpanel", { name: "파일" })).toContainText("kept text");

  await menu(page, "세션 끝내기");
  const confirm = page.getByRole("dialog", { name: "세션 끝내기 · Tidy the memo", exact: true });
  await expect(confirm).toContainText(realpathSync(folder));
  await confirm.getByRole("button", { name: "세션 끝내기", exact: true }).click();
  await expect.poll(async () => (await task(stack, id)).closedHow).toBe("ended");
  expect(readdirSync(folder)).toEqual(["memo.txt"]);
  expect(readFileSync(join(folder, "memo.txt"), "utf8")).toBe("kept text\n");
  expect(await projects(stack)).toEqual([]);
});

test("a lost answer opens the same task", async ({ page, stack }) => {
  test.slow();
  // The request reaches the daemon; its answer and everything after it never reach the app.
  let start: number | undefined;
  let cut = false;
  await page.routeWebSocket(/\/ws\?token=/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      if (typeof message !== "string" && !cut) {
        const body = JSON.parse(new TextDecoder().decode(decodeFrame(message).body));
        if (body.method === "agents.start") start = body.id;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      if (typeof message !== "string" && !cut && start !== undefined) {
        const frame = decodeFrame(message);
        const body = JSON.parse(new TextDecoder().decode(frame.body));
        if (body.type === "response" && body.id === start) {
          cut = true;
          void socket.close();
          return;
        }
      }
      socket.send(message);
    });
  });
  await open(page, stack, "/agents");
  const dialog = await openStart(page);
  await expect(dialog.getByRole("radio", { name: "독립 폴더", exact: true })).toBeChecked();
  await page.keyboard.type("Count the lost answers");
  await page.keyboard.press("Control+Enter");
  await expect(dialog.getByRole("alert")).toContainText("시작했는지 확인하지 못했습니다.");
  expect(cut).toBe(true);
  const [first] = await tasks(stack);

  await stack.stopDaemon();
  await stack.startDaemon();
  await page.reload();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  const again = await openStart(page);
  await expect(again.getByLabel("지시문", { exact: true })).toHaveValue("Count the lost answers");
  await again.getByRole("button", { name: "시작", exact: true }).click();
  await expect(again).toBeHidden();
  await expect(detail(page)).toContainText("Count the lost answers");
  expect(await selected(page)).toBe(first?.id);
  expect((await tasks(stack)).map((one) => one.id)).toEqual([first?.id]);
});

test("a used work folder is not discarded", async ({ page, stack }) => {
  test.slow();
  const id = await stack.waitingAgent("Shared folder");
  const folder = (await task(stack, id)).worktreePath as string;
  await open(page, stack, "/terminal");
  const shell = await shellIn(page, stack, folder);
  await stack.rpc("terminal.rename", { id: shell, title: "옆 셸" });

  await page.keyboard.press("Control+1");
  await page
    .getByRole("button")
    .filter({ has: page.getByText("Shared folder", { exact: true }) })
    .click();
  await menu(page, "폐기");
  const confirm = page.getByRole("dialog", { name: "작업 폴더와 브랜치 삭제 · Shared folder", exact: true });
  const discard = confirm.getByRole("button", { name: "작업 폴더와 브랜치 삭제", exact: true });
  await discard.click();
  await expect(confirm).toContainText("다른 곳에서 쓰고 있어 작업 폴더를 지우지 않았습니다.");
  await expect(confirm).toContainText('터미널 "옆 셸"');
  expect(existsSync(folder)).toBe(true);
  expect((await task(stack, id)).state).not.toBe("closed");

  await stack.rpc("terminal.close", { id: shell });
  await discard.click();
  await expect.poll(async () => (await task(stack, id)).closedHow).toBe("discarded");
  await expect.poll(() => existsSync(folder)).toBe(false);
});

// Writes its process number at each launch and ends when told to.
const PLAIN_TOOL = String.raw`echo "$$" > "$HOME/pid-$DEVBOX_AGENT_ID"
read -r line
`;

test("failures keep the draft and the files", async ({ page, stack }) => {
  test.slow();
  await addTools(stack, {
    missing: { hooks: "none" },
    plain: { hooks: "none", script: PLAIN_TOOL },
    // Claude Code that fails before it has a conversation.
    broken: { hooks: "claude", script: "exit 1\n" },
  });
  const folder = join(stack.home, "work");
  const vanished = join(stack.home, "vanished");
  mkdirSync(folder);
  mkdirSync(vanished);
  writeFileSync(join(folder, "memo.txt"), "kept text\n");
  await open(page, stack, "/agents");

  // A missing tool, then a folder that is gone: the draft stays both times, also over a reload.
  let dialog = await openStart(page);
  await chooseTool(page, "missing");
  await expect(terminalWay(page)).toBeChecked();
  await dialog.getByLabel("지시문", { exact: true }).fill("Keep this draft");
  await dialog.getByRole("button", { name: "시작", exact: true }).click();
  await expect(dialog.getByRole("alert")).toContainText("devbox-e2e-no-such-tool");
  await chooseTool(page, "plain");
  await expect(terminalWay(page)).toBeChecked();
  await chooseFolder(page, vanished);
  rmSync(vanished, { recursive: true });
  await dialog.getByRole("button", { name: "시작", exact: true }).click();
  await expect(dialog.getByRole("alert")).toContainText(`폴더를 열 수 없습니다: ${vanished}`);
  await page.reload();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  dialog = await openStart(page);
  await expect(dialog.getByLabel("지시문", { exact: true })).toHaveValue("Keep this draft");
  expect(await tasks(stack)).toEqual([]);

  // A running tool stays the same process over a lost connection.
  await chooseFolder(page, folder);
  await dialog.getByRole("button", { name: "시작", exact: true }).click();
  await expect(detail(page)).toContainText("Keep this draft");
  const id = await selected(page);
  const pidFile = join(stack.home, `pid-${id}`);
  await expect.poll(() => existsSync(pidFile) && readFileSync(pidFile, "utf8").endsWith("\n")).toBe(true);
  const pid = Number(readFileSync(pidFile, "utf8"));
  // The tool runs a little before the daemon has written down its shell. A daemon ended in between ends it.
  await expect.poll(async () => (await task(stack, id)).terminalId).toBeTruthy();
  const panePid = async () =>
    execFileSync(
      stack.tmux.binary,
      [
        "-L",
        `devbox-${stack.instance}`,
        "display-message",
        "-p",
        "-t",
        `=${(await task(stack, id)).terminalId}:`,
        "#{pane_pid}",
      ],
      { env: stack.env, encoding: "utf8", timeout: 5000 },
    ).trim();
  const holder = await panePid();
  expect(holder).toMatch(/^\d+$/);
  await stack.stopDaemon();
  await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
  await stack.startDaemon();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  expect(await panePid()).toBe(holder);
  // Signal 0 only asks whether the process is still there.
  expect(process.kill(pid, 0)).toBe(true);
  expect(readFileSync(pidFile, "utf8")).toBe(`${pid}\n`);

  // A folder that became a link is not resumed into.
  const terminal = detail(page).getByRole("tabpanel", { name: "터미널" }).locator("[data-keyscope=terminal]");
  await expect(terminal.locator(".xterm-rows")).toBeVisible();
  await expect(terminal.getByRole("status")).toHaveCount(0);
  await terminal.click();
  await expect(terminal.locator(".xterm-helper-textarea")).toBeFocused();
  await page.keyboard.type("done\n");
  const resume = detail(page).getByRole("button", { name: "재개", exact: true });
  await expect(resume).toBeVisible({ timeout: 10_000 });
  const moved = join(stack.home, "moved");
  renameSync(folder, moved);
  symlinkSync(moved, folder);
  await resume.click();
  await expect(detail(page)).toContainText(`폴더를 열 수 없습니다: ${folder}`);
  expect((await task(stack, id)).state).not.toBe("closed");
  expect(readFileSync(join(moved, "memo.txt"), "utf8")).toBe("kept text\n");

  // A conversation that cannot be resumed leaves its task and files too.
  dialog = await openStart(page);
  await chooseTool(page, "broken");
  await terminalWay(page).check();
  await chooseFolder(page, moved);
  await dialog.getByLabel("지시문", { exact: true }).fill("Talk again");
  await dialog.getByRole("button", { name: "시작", exact: true }).click();
  await expect(detail(page)).toContainText("Talk again");
  const talk = await selected(page);
  await expect.poll(async () => (await task(stack, talk)).state).toBe("failed");
  await detail(page).getByRole("button", { name: "재개", exact: true }).click();
  await expect(detail(page).getByRole("button", { name: "새 대화로 시작" })).toBeVisible();
  expect((await task(stack, talk)).reason).toBe("claude_conversation_missing");
  expect((await tasks(stack)).map((one) => [one.id, one.state === "closed"]).toSorted()).toEqual(
    [
      [id, false],
      [talk, false],
    ].toSorted(),
  );
  expect(readFileSync(join(moved, "memo.txt"), "utf8")).toBe("kept text\n");
});
