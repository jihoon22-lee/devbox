import { execFileSync } from "node:child_process";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { expect, type Stack, test } from "./support";

// Opens a run log, so the fixture has the runtime's own slice.
test.use({ runtimeEnabled: true });

const workbench = (page: Page) => page.locator("[data-workbench]");
const pane = (page: Page, key: string) => page.locator(`[data-workbench] [data-pane-target="${key}"]`);
const panes = (page: Page) => page.locator("[data-workbench] [data-pane-target]");
const tabs = (page: Page) => page.getByRole("tablist", { name: "열린 탭" }).getByRole("tab");
const input = (of: Locator) => of.locator(".xterm-helper-textarea");
/** The terminal of a task's pane; the detail around it has status lines of its own. */
const shellOfTask = (of: Locator) => of.locator('[data-keyscope="terminal"]');
const list = (page: Page) => page.getByRole("complementary", { name: "목록" });
const taskRow = (page: Page, title: string) =>
  list(page)
    .getByRole("button")
    .filter({ has: page.getByText(title, { exact: true }) })
    .first();
const section = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name, exact: true });
const shells = async (stack: Stack) => (await stack.rpc("terminal.list", { projectId: null })).items;

function tmux(stack: Stack, ...args: string[]) {
  const options = { env: stack.env, encoding: "utf8" as const, timeout: 5000 };
  return execFileSync(stack.tmux.binary, ["-L", `devbox-${stack.instance}`, ...args], options).trim();
}
/** The attach clients of one session. A second attach shows as another process. */
const clients = (stack: Stack, id: string) => tmux(stack, "list-clients", "-t", `=${id}`, "-F", "#{client_pid}");
const screenOf = (stack: Stack, id: string) => tmux(stack, "capture-pane", "-p", "-t", `=${id}:`);

/** Tasks of the fake tool only run without a scope, which the runtime fixture would give them. */
async function tasksWithoutScope(stack: Stack) {
  await stack.stopDaemon();
  stack.env.DEVBOX_NO_SCOPE = "1";
  await stack.startDaemon();
}

async function projects(stack: Stack) {
  const alpha = (await stack.rpc("projects.add", { path: join(stack.home, "projects/alpha") })).id;
  return { alpha, gamma: await stack.gammaProjectId() };
}

async function newShell(stack: Stack, projectId: string | null, title = "web") {
  const params = { projectId, cwd: null, title, command: null, attachZellij: null };
  return (await stack.rpc("terminal.create", params)).id;
}

async function open(page: Page, stack: Stack, path = "/agents") {
  await page.goto(`${path}?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
}

async function attached(of: Locator) {
  await expect(of.locator(".xterm-rows")).toBeVisible();
  await expect(of.getByRole("status")).toHaveCount(0);
}
/** Attached and has the keyboard. Never clicks, so a lost focus shows. */
async function ready(of: Locator) {
  await attached(of);
  await expect(input(of)).toBeFocused();
}

async function chooseScope(page: Page, name: string) {
  await page.keyboard.press("Control+Shift+O");
  const dialog = page.getByRole("dialog", { name: "프로젝트", exact: true });
  await dialog.getByRole("combobox", { name: "프로젝트 검색" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "프로젝트 전환" })).toHaveText(name);
}

async function rowMenu(page: Page, id: string, item: string) {
  await page
    .locator(`[data-terminal-list-session="${id}"]`)
    .getByRole("button", { name: / 메뉴$/ })
    .click();
  await page.getByRole("menuitem", { name: item, exact: true }).click();
}

async function box(of: Locator) {
  const found = await of.boundingBox();
  if (!found) throw new Error("no box");
  return found;
}

test("two projects stay side by side when the scope changes", async ({ page, stack }) => {
  test.slow();
  const { alpha, gamma } = await projects(stack);
  const left = await newShell(stack, alpha);
  const right = await newShell(stack, gamma);
  await open(page, stack, "/terminal");
  await page.locator(`[data-terminal-list-session="${left}"]`).getByRole("button").first().click();
  await ready(pane(page, `terminal:${left}`));
  await rowMenu(page, right, "현재 칸 오른쪽으로");
  await ready(pane(page, `terminal:${right}`));

  const head = (id: string) => pane(page, `terminal:${id}`).locator(":scope > header");
  await expect(head(left)).toContainText("web");
  await expect(head(left)).toContainText("alpha");
  await expect(head(right)).toContainText("web");
  await expect(head(right)).toContainText("gamma");
  // Off the middle, so a ratio that is not restored shows.
  const divider = page.getByRole("separator", { name: "칸 너비" });
  await divider.focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(divider).toHaveAttribute("aria-valuenow", "60");
  await pane(page, `terminal:${right}`).locator(".xterm").click();

  const mark = (id: string) => pane(page, `terminal:${id}`).locator(".xterm");
  for (const id of [left, right]) await mark(id).evaluate((node) => node.setAttribute("data-e2e-mounted", "before"));
  const attachedBefore = [clients(stack, left), clients(stack, right)];
  for (const pid of attachedBefore) expect(pid).toMatch(/^\d+$/);
  for (const name of ["전체", "gamma", "미연결"]) {
    await chooseScope(page, name);
    await expect(panes(page)).toHaveCount(2);
    for (const id of [left, right]) await expect(mark(id)).toHaveAttribute("data-e2e-mounted", "before");
    expect([clients(stack, left), clients(stack, right)]).toEqual(attachedBefore);
  }

  const widths = async () => {
    const [a, b] = [await box(pane(page, `terminal:${left}`)), await box(pane(page, `terminal:${right}`))];
    expect(a.x, "left stays left").toBeLessThan(b.x);
    return a.width / b.width;
  };
  const ratio = await widths();
  await page.reload();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await attached(pane(page, `terminal:${left}`));
  await attached(pane(page, `terminal:${right}`));
  expect(await widths()).toBeCloseTo(ratio, 1);
  await expect(divider).toHaveAttribute("aria-valuenow", "60");
  await expect(pane(page, `terminal:${right}`)).toHaveAttribute("aria-current", "true");
  await expect(panes(page)).toHaveCount(2);
  expect(await shells(stack)).toHaveLength(2);
});

test("a late paste reaches neither pane", async ({ page, stack }) => {
  test.slow();
  await tasksWithoutScope(stack);
  const { alpha } = await projects(stack);
  const shell = await newShell(stack, alpha);
  const taskId = await stack.waitingAgent();
  const agentShell = (await shells(stack)).find((session) => session.kind === "agent")?.id as string;
  // The clipboard answers only when the test says so.
  await page.addInitScript(() => {
    const held: ((text: string) => void)[] = [];
    Object.assign(window, { heldPastes: held });
    navigator.clipboard.readText = () => new Promise<string>((resolve) => held.push(resolve));
  });
  const asked = () => page.evaluate(() => (window as unknown as { heldPastes: unknown[] }).heldPastes.length);
  const answer = (text: string) =>
    page.evaluate(
      (text) => (window as unknown as { heldPastes: ((t: string) => void)[] }).heldPastes.shift()!(text),
      text,
    );

  await open(page, stack, "/terminal");
  await page.locator(`[data-terminal-list-session="${shell}"]`).getByRole("button").first().click();
  const left = pane(page, `terminal:${shell}`);
  await ready(left);
  await section(page, "에이전트").click();
  await list(page).getByRole("button", { name: "Waiting one 메뉴" }).click();
  await page.getByRole("menuitem", { name: "현재 칸 오른쪽으로" }).click();
  const right = shellOfTask(pane(page, `agent:${taskId}`));
  await attached(right);
  await expect.poll(() => clients(stack, agentShell)).toMatch(/^\d+$/);
  expect((await box(left)).x).toBeLessThan((await box(right)).x);
  await left.locator(".xterm").click();
  await expect(input(left)).toBeFocused();

  // The stand-in reaches the shell when nothing changes meanwhile, so an absent text below means refused.
  await page.keyboard.press("Control+Shift+V");
  await expect.poll(asked).toBe(1);
  await answer("paste-arrives");
  await expect.poll(() => screenOf(stack, shell)).toContain("paste-arrives");
  await page.keyboard.press("Control+U");

  await page.keyboard.press("Control+Shift+V");
  await expect.poll(asked).toBe(1);
  await right.locator(".xterm").click();
  await expect(input(right)).toBeFocused();
  const before = [clients(stack, shell), clients(stack, agentShell)];
  await stack.stopDaemon();
  await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
  await stack.startDaemon();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  for (const [index, id] of [shell, agentShell].entries()) {
    await expect.poll(() => clients(stack, id)).toMatch(/^\d+$/);
    expect(clients(stack, id), "attached again").not.toBe(before[index]);
  }
  await attached(left);
  await attached(right);
  await answer("paste-late-text");
  const refused = page.getByText("연결이나 입력 위치가 바뀌어 붙여넣지 않았습니다");
  // One notice in all: no second one of another wording about the same paste.
  const notices = page.getByText(/붙여넣/);
  await expect(refused).toHaveCount(1);
  await expect(notices).toHaveCount(1);

  // Unsent input: the fake task takes a whole line as its answer.
  await right.locator(".xterm").click();
  await expect(input(right)).toBeFocused();
  await page.keyboard.type("after-the-paste");
  await expect.poll(() => screenOf(stack, agentShell)).toContain("after-the-paste");
  expect(screenOf(stack, shell)).not.toContain("after-the-paste");
  expect(screenOf(stack, shell)).not.toContain("paste-late-text");
  expect(screenOf(stack, agentShell)).not.toContain("paste-late-text");
  await expect(notices).toHaveCount(1);
});

/** Moves the focus with `key` until it is on `target`. */
async function reach(page: Page, target: Locator, key: string) {
  for (let count = 0; count < 20; count++) {
    if (await target.evaluate((node) => node === document.activeElement)) return;
    await page.keyboard.press(key);
  }
  await expect(target).toBeFocused();
}

async function command(page: Page, label: string) {
  await page.keyboard.press("Control+Shift+P");
  await page.keyboard.type(label);
  await expect(page.getByRole("option").first()).toContainText(label);
  await page.keyboard.press("Enter");
}

/** Picks a menu item by the arrow keys. */
async function choose(page: Page, name: string) {
  const item = page.getByRole("menuitem", { name, exact: true });
  await expect(item).toBeVisible();
  await expect(item).toBeEnabled();
  const menu = page.getByRole("menu").filter({ has: item });
  await expect.poll(() => menu.evaluate((node) => node.contains(document.activeElement))).toBe(true);
  // Roving focus moves on a later task. A second key on the old item repeats
  // the same move and can outlive the menu. Observe every keyboard step.
  const enabled = menu.getByRole("menuitem", { disabled: false });
  await page.keyboard.press("Home");
  const count = await enabled.count();
  for (let index = 0; index < count; index++) {
    await expect(enabled.nth(index)).toBeFocused();
    if (await item.evaluate((node) => document.activeElement === node)) break;
    if (index + 1 < count) await page.keyboard.press("ArrowDown");
  }
  await expect(item).toBeFocused();
  await page.keyboard.press("Enter");
}

/** In the move dialog: picks `option` of the list `name`, by Tab, the arrows and Enter. */
async function pick(page: Page, dialog: Locator, name: string, option: string) {
  await reach(page, dialog.getByRole("combobox", { name }), "Tab");
  await page.keyboard.press("Enter");
  const wanted = page.getByRole("option", { name: option, exact: true });
  await expect(wanted).toBeVisible();
  await page.keyboard.press("Home");
  await reach(page, wanted, "ArrowDown");
  await page.keyboard.press("Enter");
  await expect(wanted).toBeHidden();
}

test("the keyboard alone splits, moves and merges", async ({ page, stack }) => {
  test.slow();
  await open(page, stack);
  const all = async () => (await shells(stack)).map((session) => session.id);
  const added = async (known: string[]) => {
    let fresh: string[] = [];
    await expect.poll(async () => (fresh = (await all()).filter((id) => !known.includes(id))).length).toBe(1);
    return fresh[0] as string;
  };
  const shown = (id: string) => pane(page, `terminal:${id}`);

  await page.keyboard.press("Control+Shift+T");
  const a = await added([]);
  await ready(shown(a));

  await page.keyboard.press("Control+Shift+E");
  const b = await added([a]);
  await ready(shown(b));
  expect((await box(shown(a))).x).toBeLessThan((await box(shown(b))).x);

  await page.keyboard.press("Control+Alt+ArrowLeft");
  await ready(shown(a));

  await command(page, "칸 메뉴 열기");
  await choose(page, "칸 옮기기…");
  const moving = page.getByRole("dialog", { name: "칸 옮기기" });
  await pick(page, moving, "위치", "아래");
  await reach(page, moving.getByRole("button", { name: "옮기기" }), "Tab");
  await page.keyboard.press("Enter");
  await expect(moving).toBeHidden();
  await ready(shown(a));
  const [top, bottom] = [await box(shown(b)), await box(shown(a))];
  expect(top.y + top.height).toBeLessThanOrEqual(bottom.y);
  expect(bottom.x).toBeCloseTo(top.x, 0);

  await page.keyboard.press("Control+Shift+T");
  const c = await added([a, b]);
  await ready(shown(c));
  await expect(tabs(page)).toHaveCount(2);
  // With two tabs, the recent one and back, each with the pane that had the focus there.
  await page.keyboard.press("Control+Tab");
  await ready(shown(a));
  await page.keyboard.press("Control+Tab");
  await ready(shown(c));

  await command(page, "탭 메뉴 열기");
  await choose(page, "다른 탭에 합치기…");
  const merging = page.getByRole("dialog", { name: "다른 탭에 합치기" });
  // The place offered first is the upper pane of the other tab, on its right.
  await reach(page, merging.getByRole("button", { name: "옮기기" }), "Tab");
  await page.keyboard.press("Enter");
  await expect(merging).toBeHidden();
  await ready(shown(c));
  await expect(tabs(page)).toHaveCount(1);
  await expect(panes(page)).toHaveCount(3);
  const [first, second, below] = [await box(shown(b)), await box(shown(c)), await box(shown(a))];
  expect(second.x).toBeGreaterThanOrEqual(first.x + first.width);
  expect(second.y).toBeCloseTo(first.y, 0);
  expect(below.y).toBeGreaterThanOrEqual(first.y + first.height);
  expect(below.width).toBeGreaterThan(first.width + second.width);

  // One tab: nothing to go through.
  await page.keyboard.press("Control+Tab");
  await ready(shown(c));
  // F6 is the shell's own; Ctrl+F6 leaves it, and from there F6 goes on.
  await page.keyboard.press("F6");
  await ready(shown(c));
  await page.keyboard.press("Control+U");
  await page.keyboard.press("Control+F6");
  await expect.poll(() => list(page).evaluate((node) => node.contains(document.activeElement))).toBe(true);
  await page.keyboard.press("F6");
  await expect(tabs(page)).toBeFocused();
  await page.keyboard.press("F6");
  await ready(shown(c));

  expect((await shells(stack)).map((session) => [session.id, session.alive]).toSorted()).toEqual(
    [a, b, c].map((id) => [id, true]).toSorted(),
  );
});

test("a hidden task still asks", async ({ page, stack }) => {
  test.slow();
  await tasksWithoutScope(stack);
  const gamma = await stack.gammaProjectId();
  await stack.rpc("runtime.define", {
    projectId: gamma,
    saveTo: "thisPc",
    def: {
      kind: "task",
      id: "endless",
      command: "i=0; while :; do i=$((i+1)); echo endless-$i; sleep 0.1; done",
      cwd: null,
      env: {},
      target: "linux",
      dependsOn: [],
      worktree: null,
      secrets: [],
    },
  });
  await stack.rpc("runtime.start", { projectId: gamma, id: "endless", worktree: null });
  const taskId = await stack.waitingAgent();
  const agentShell = (await shells(stack)).find((session) => session.kind === "agent")?.id as string;
  await page.addInitScript(
    (id) => localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 })),
    gamma,
  );
  await open(page, stack);
  await taskRow(page, "Waiting one").dblclick();
  await attached(shellOfTask(pane(page, `agent:${taskId}`)));
  await expect.poll(() => clients(stack, agentShell)).toMatch(/^\d+$/);

  await section(page, "실행").click();
  await page.getByRole("button", { name: "endless 로그", exact: true }).click();
  const log = workbench(page).getByRole("log", { name: "로그 줄" });
  /** The newest numbered line that is in sight. */
  const newest = () =>
    log.evaluate((node) => {
      const box = node.getBoundingClientRect();
      let found = 0;
      for (const element of node.querySelectorAll("*")) {
        const match = /endless-(\d+)\s*$/.exec(element.textContent ?? "");
        const at = element.getBoundingClientRect();
        if (match && at.height > 0 && at.top < box.bottom && at.bottom > box.top)
          found = Math.max(found, Number(match[1]));
      }
      return found;
    });
  await expect.poll(newest).toBeGreaterThan(0);
  await tabs(page).filter({ hasText: "endless" }).dblclick();
  await expect(tabs(page)).toHaveCount(2);

  const left = await newest();
  await page.keyboard.press("Control+Shift+T");
  await expect.poll(async () => (await shells(stack)).length).toBe(2);
  const mine = (await shells(stack)).find((session) => session.kind !== "agent")?.id as string;
  await ready(pane(page, `terminal:${mine}`));
  await expect(tabs(page)).toHaveCount(3);
  await expect.poll(() => clients(stack, agentShell)).toBe("");
  expect(clients(stack, mine)).toMatch(/^\d+$/);
  await expect(panes(page)).toHaveCount(1);

  const count = async (name: RegExp) =>
    Number(/\d+/.exec((await page.getByLabel(name).first().getAttribute("aria-label")) ?? "")?.[0]);
  const needed = /^주의가 필요한 에이전트 작업 \d+개$/;
  const unread = /^알림 \d+개$/;
  await expect.poll(() => count(needed)).toBe(1);
  const before = await count(unread);
  await stack.waitingAgent("Second one");
  await expect.poll(() => count(needed)).toBe(2);
  await expect.poll(() => count(unread)).toBeGreaterThan(before);
  await ready(pane(page, `terminal:${mine}`));

  await page.keyboard.type("echo here-$((40+2))\n");
  await expect(pane(page, `terminal:${mine}`).locator(".xterm-rows")).toContainText("here-42");

  const written = async () => {
    const { runs } = await stack.rpc("runtime.list", { projectId: gamma, cursor: null });
    return runs.find((run) => run.defId === "endless")!.id;
  };
  const runId = await written();
  await tabs(page).filter({ hasText: "endless" }).click();
  await expect(pane(page, `run:${runId}`)).toBeVisible();
  // The lines went on while the tab was hidden: what shows now is past them, not where it was left.
  await expect.poll(newest).toBeGreaterThan(left + 10);
});

/** `localStorage` as 1.0.5 left it: no `all` layout. */
function oldStorage(layout: { [scope: string]: object[] }, project: string, runId: string) {
  const byProject = Object.fromEntries(
    Object.entries(layout).map(([scope, roots], at) => {
      const tabs = roots.map((root, index) => ({ id: `00000000-0000-4000-8000-0000000000${at}${index}`, root }));
      return [scope, { tabs, active: tabs[0]?.id }];
    }),
  );
  const kept = (data: object) => JSON.stringify({ at: 1, data });
  return {
    "devbox.terminalLayout": JSON.stringify({ state: { byProject }, version: 0 }),
    "devbox.currentProject": JSON.stringify({ state: { id: project }, version: 0 }),
    [`devbox.workspace.v1.files.${project}`]: kept({
      group: 0,
      tabs: [{ path: "initial.txt", group: 0, pinned: true, active: true }],
    }),
    [`devbox.workspace.v1.run.${project}`]: kept({ runId }),
  };
}

test("an old layout opens once", async ({ page, stack }) => {
  test.slow();
  const { alpha, gamma } = await projects(stack);
  const [loose, one, two, three] = [
    await newShell(stack, null),
    await newShell(stack, alpha),
    await newShell(stack, alpha),
    await newShell(stack, gamma),
  ];
  await stack.rpc("runtime.define", {
    projectId: gamma,
    saveTo: "thisPc",
    def: {
      kind: "task",
      id: "once",
      command: "echo once",
      cwd: null,
      env: {},
      target: "linux",
      dependsOn: [],
      worktree: null,
      secrets: [],
    },
  });
  const run = (await stack.rpc("runtime.start", { projectId: gamma, id: "once", worktree: null })).id;
  const leaf = (session: string) => ({ kind: "leaf", session });
  const old = oldStorage(
    {
      none: [leaf(loose)],
      [`project:${alpha}`]: [{ kind: "split", dir: "row", ratio: 0.5, a: leaf(one), b: leaf(two) }],
      [`project:${gamma}`]: [leaf(three)],
    },
    gamma,
    run,
  );
  // Once: a script that runs again on reload would write the old keys back itself.
  await page.addInitScript((old) => {
    if (sessionStorage.getItem("seeded")) return;
    sessionStorage.setItem("seeded", "1");
    for (const [key, value] of Object.entries(old)) localStorage.setItem(key, value);
  }, old);
  await open(page, stack, "/terminal");

  const wanted = [
    ...[loose, one, two, three].map((id) => `terminal:${id}`),
    `document:project:${gamma}:initial.txt`,
    `run:${run}`,
  ];
  const everyPane = async () => {
    const found: string[] = [];
    for (const tab of await tabs(page).all()) {
      await tab.click();
      await expect(tab).toHaveAttribute("aria-selected", "true");
      found.push(...(await panes(page).evaluateAll((all) => all.map((one) => one.getAttribute("data-pane-target")!))));
    }
    return found;
  };
  await expect(tabs(page)).toHaveCount(5);
  const opened = await everyPane();
  expect(opened.filter((key) => key.startsWith("terminal:")).toSorted()).toEqual(wanted.slice(0, 4).toSorted());
  expect(opened).toHaveLength(wanted.length);
  expect(opened).toContain(`run:${run}`);
  expect(opened.filter((key) => key.startsWith("document:"))).toHaveLength(1);
  const stored = () =>
    page.evaluate((keys) => Object.fromEntries(keys.map((key) => [key, localStorage.getItem(key)])), Object.keys(old));
  // The current project is the app's own to rewrite.
  const { "devbox.currentProject": _, ...untouched } = old;
  expect(await stored()).toMatchObject(untouched);

  // The tab with the loose shell.
  const holding = async (key: string) => {
    for (const tab of await tabs(page).all()) {
      await tab.click();
      await expect(tab).toHaveAttribute("aria-selected", "true");
      if (await pane(page, key).count()) return tab;
    }
    throw new Error(`No tab has ${key}`);
  };
  await holding(`terminal:${loose}`);
  await page.keyboard.press("Control+Shift+W");
  await expect(tabs(page)).toHaveCount(4);
  await page.reload();
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await expect(tabs(page)).toHaveCount(4);
  expect(await everyPane()).not.toContain(`terminal:${loose}`);
  expect(await shells(stack)).toHaveLength(4);
});
