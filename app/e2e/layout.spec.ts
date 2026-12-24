import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator } from "@playwright/test";
import { startChat, useWords } from "./measure";
import { near, pixelsOf, type Rgba } from "./pixels";
import { expect, showScale, test } from "./support";

type Box = { x: number; y: number; width: number; height: number };
// The smallest main window (tauri.conf.json minWidth/minHeight); 150% leaves 640×400 CSS px.
const WINDOW = { width: 960, height: 600 };
const LONG = "customer-portal-billing-reconciliation-service-with-an-extremely-long-project-name";
test.use({ viewport: WINDOW });

const at = (path: string, gateway: string) =>
  `${path}${path.includes("?") ? "&" : "?"}gateway=${encodeURIComponent(gateway)}`;
async function box(locator: Locator): Promise<Box> {
  const found = await locator.boundingBox();
  if (!found) throw new Error("no box");
  return found;
}
/** Opening a popup hides its trigger from role queries. Read both current rectangles in the
 * same frame via aria-controls, since content may reflow while Playwright waits to click. */
async function popupBoxes(popup: Locator) {
  return popup.evaluate((content) => {
    const trigger = document.querySelector(`button[aria-controls="${CSS.escape(content.id)}"]`);
    if (!trigger) throw new Error("No trigger for open popup");
    const rect = (element: Element): Box => {
      const { x, y, width, height } = element.getBoundingClientRect();
      return { x, y, width, height };
    };
    return { trigger: rect(trigger), content: rect(content) };
  });
}
/** Window pixels, which zoom scales: positions compare as they look. */
function expectInside(content: Box, label: string) {
  expect(content.x, `${label}: left edge`).toBeGreaterThanOrEqual(-0.5);
  expect(content.y, `${label}: top edge`).toBeGreaterThanOrEqual(-0.5);
  expect(content.x + content.width, `${label}: right edge`).toBeLessThanOrEqual(WINDOW.width + 0.5);
  expect(content.y + content.height, `${label}: bottom edge`).toBeLessThanOrEqual(WINDOW.height + 0.5);
}
/** All of `content` shows in `frame`. */
async function inside(content: Locator, frame: Locator, label: string) {
  const [a, b] = [await box(content), await box(frame)];
  expect(a.x, `${label}: left`).toBeGreaterThanOrEqual(b.x - 0.5);
  expect(a.x + a.width, `${label}: right`).toBeLessThanOrEqual(b.x + b.width + 0.5);
  expect(a.y, `${label}: top`).toBeGreaterThanOrEqual(b.y - 0.5);
  expect(a.y + a.height, `${label}: bottom`).toBeLessThanOrEqual(b.y + b.height + 0.5);
}
/** The middle of `node` shows, and nothing lies over it. */
async function expectHit(node: Locator, label: string) {
  const hit = await node.evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect();
    return element.contains(document.elementFromPoint(x + width / 2, y + height / 2));
  });
  expect(hit, `${label} can be seen`).toBe(true);
}
/** Opened under (or, flipped, over) its trigger within 8 px, and inside the window. */
function expectBeside(content: Box, trigger: Box, label: string) {
  const below = content.y >= trigger.y + trigger.height - 1;
  const gap = below ? content.y - (trigger.y + trigger.height) : trigger.y - (content.y + content.height);
  expect(gap, `${label}: gap to its trigger`).toBeGreaterThanOrEqual(-1);
  expect(gap, `${label}: gap to its trigger`).toBeLessThanOrEqual(8);
  expectInside(content, label);
}

test("poppers-open-at-their-trigger-and-selects-keep-one-line-at-each-ui-scale", async ({ page, stack }) => {
  test.slow();
  const taskId = await stack.waitingAgent();
  // A long project name, and enough projects that the project list is taller than the window.
  const ids: string[] = [];
  for (const name of [LONG, ...Array.from({ length: 14 }, (_, index) => `scale-${index + 10}`)]) {
    mkdirSync(join(stack.home, "projects", name), { recursive: true });
    ids.push((await stack.rpc("projects.add", { path: join(stack.home, "projects", name) })).id);
  }
  await page.addInitScript(
    (id) => localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 })),
    ids[0],
  );
  for (const scale of [1, 1.25, 1.5]) {
    await test.step(`UI scale ${scale * 100}%`, async () => {
      await showScale(page, at(`/agents?id=${taskId}`, stack.gatewayUrl), scale);
      // Menu.tsx aligns the menu's end with its trigger's.
      const more = page
        .getByRole("article", { name: "에이전트 작업 상세" })
        .getByRole("button", { name: "더 보기", exact: true });
      await more.click();
      const menu = page.getByRole("menu");
      await expect(menu).toBeVisible();
      const { trigger, content } = await popupBoxes(menu);
      expectBeside(content, trigger, "[더 보기] menu");
      const end = content.x + content.width - (trigger.x + trigger.width);
      expect(Math.abs(end), "[더 보기] menu end edge").toBeLessThanOrEqual(1);
      await page.keyboard.press("Escape");
      await expect(menu).toBeHidden();

      // Tooltip.tsx: to the right of its activity bar button, 6 px away, centred on it.
      const section = page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name: "에이전트" });
      await section.hover();
      const tip = page.locator("[data-radix-popper-content-wrapper] > *");
      await expect(tip).toBeVisible();
      const [button, bubble] = [await box(section), await box(tip)];
      const gap = bubble.x - (button.x + button.width);
      expect(gap, "tooltip gap").toBeGreaterThanOrEqual(0);
      expect(gap, "tooltip gap").toBeLessThanOrEqual(8);
      const middle = bubble.y + bubble.height / 2 - (button.y + button.height / 2);
      expect(Math.abs(middle), "tooltip centre").toBeLessThanOrEqual(1);
      expectInside(bubble, "tooltip");
      await page.keyboard.press("Escape");
      await expect(tip).toBeHidden();

      // The list, with its [새 작업], is collapsed at this width.
      await page.keyboard.press("Control+Shift+N");
      const dialog = page.getByRole("dialog", { name: "새 에이전트 작업", exact: true });
      // Opened from a task's detail, the form starts in that folder.
      await dialog.getByRole("radio", { name: "작업 폴더", exact: true }).check();
      // The tool's answer adds lines: measured once it is in.
      await expect(dialog.getByRole("radio", { name: "터미널", exact: true })).toBeChecked();
      // A long chosen name stays on the trigger's one line, cut with an ellipsis, whole in the title.
      const project = dialog.getByRole("combobox", { name: "프로젝트", exact: true });
      await expect(project).toHaveAttribute("title", LONG);
      const value = project.locator("span").first();
      const [field, text] = [await box(project), await box(value)];
      expect(text.y, "value top").toBeGreaterThanOrEqual(field.y);
      expect(text.y + text.height, "value bottom").toBeLessThanOrEqual(field.y + field.height);
      expect(
        await value.evaluate((node) => ({
          overflow: getComputedStyle(node).textOverflow,
          wrap: getComputedStyle(node).whiteSpace,
          cut: node.scrollWidth > node.clientWidth,
        })),
        "value is one cut line",
      ).toEqual({ overflow: "ellipsis", wrap: "nowrap", cut: true });
      const list = page.getByRole("listbox");
      await project.press("Enter");
      await expect(list).toBeVisible();
      const projectList = await popupBoxes(list);
      expectBeside(projectList.content, projectList.trigger, "[프로젝트] list");
      await page.keyboard.press("Escape");
      await expect(list).toBeHidden();
      // Short options: the list starts at the trigger's start edge and takes the trigger's width.
      const tool = dialog.getByRole("combobox", { name: "도구", exact: true });
      await tool.press("Enter");
      await expect(list).toBeVisible();
      const { trigger: toolField, content: toolList } = await popupBoxes(list);
      expectBeside(toolList, toolField, "[도구] list");
      expect(Math.abs(toolList.x - toolField.x), "[도구] list start edge").toBeLessThanOrEqual(1);
      expect(Math.abs(toolList.width - toolField.width), "[도구] list width").toBeLessThanOrEqual(1);
      await page.keyboard.press("Escape");
      await expect(list).toBeHidden();
    });
  }
});

test("grid-tile-focus-ring-shows-on-all-four-edges", async ({ page, stack }) => {
  test.slow();
  await stack.waitingAgent();
  await page.goto(at("/agents?view=grid&renderer=dom", stack.gatewayUrl));
  const grid = page.getByRole("region", { name: "에이전트 터미널 격자" });
  const tile = grid.getByRole("button", { name: "Waiting one 터미널 미리보기", exact: true });
  await expect(tile).toBeVisible({ timeout: 10_000 });
  await grid.locator("..").getByRole("button", { name: "새 창으로", exact: true }).focus();
  await page.keyboard.press("Tab");
  await expect(tile).toBeFocused();
  expect(await tile.evaluate((node) => node.matches(":focus-visible")), "keyboard focus").toBe(true);
  // The button's caption takes its natural height. Its hit area and focus layer cover the whole card.
  const card = tile.locator("..");
  expect(
    await tile.evaluate((button) => {
      const bounds = button.parentElement!.getBoundingClientRect();
      const hit = document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height * 0.75);
      return button.contains(hit);
    }),
    "the terminal part also opens this tile",
  ).toBe(true);
  for (const forcedColors of ["none", "active"] as const) {
    await page.emulateMedia({ forcedColors });
    const focusColor = await page.evaluate((forced) => {
      const probe = document.createElement("span");
      probe.style.color = forced ? "CanvasText" : "var(--accent)";
      document.body.append(probe);
      const [r, g, b] = (getComputedStyle(probe).color.match(/[\d.]+/g) ?? []).map(Number);
      probe.remove();
      return [r, g, b, 1] as Rgba;
    }, forcedColors === "active");
    // The 2 px ring lies just inside the tile. Each edge is read away from the rounded corners, and the
    // sides once beside the caption and once beside the terminal.
    const ring = await pixelsOf(page, card);
    const [w, h] = [ring.width, ring.height];
    const edges: Record<string, [number, number][]> = {
      "top edge, over the caption": [0, 1, 2].map((d) => [Math.round(w / 2), d]),
      "bottom edge": [1, 2, 3].map((d) => [Math.round(w / 2), h - d]),
      "left edge beside the caption": [0, 1, 2].map((d) => [d, 20]),
      "right edge beside the caption": [1, 2, 3].map((d) => [w - d, 20]),
      "left edge beside the terminal": [0, 1, 2].map((d) => [d, Math.round(h * 0.7)]),
      "right edge beside the terminal": [1, 2, 3].map((d) => [w - d, Math.round(h * 0.7)]),
    };
    for (const [edge, points] of Object.entries(edges))
      expect(
        points.some(([x, y]) => near(ring.at(x, y), focusColor, 40)),
        `${forcedColors} ${edge}: ${points.map(([x, y]) => ring.at(x, y).slice(0, 3).join(",")).join(" | ")}`,
      ).toBe(true);
  }
});

test("status-bar-keeps-the-daemon-version-whole-at-640-css-px", async ({ page, stack }) => {
  test.slow();
  const projectId = await stack.gammaProjectId();
  // The owned fixture repository gets a long branch, so the Git chip has to shrink.
  const branch = "feature/rc3-status-bar-overflow-check-with-a-really-long-branch-name-for-the-git-chip";
  execFileSync("git", ["-C", join(stack.home, "projects/gamma"), "checkout", "-qb", branch], {
    env: stack.env,
    stdio: "pipe",
    timeout: 5000,
  });
  await page.addInitScript(
    (id) => localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 })),
    projectId,
  );
  const footer = page.getByRole("contentinfo");
  // 960×600 at 125% and 150%: 768 and 640 CSS px wide. Below about 700 the WSL memory cell gives way.
  for (const [scale, memory] of [
    [1.25, true],
    [1.5, false],
  ] as const) {
    await test.step(`${WINDOW.width / scale} CSS px`, async () => {
      await showScale(page, at("/agents", stack.gatewayUrl), scale);
      await expect(footer.getByRole("button", { name: /^Git feature\// })).toBeVisible();
      const wsl = footer.getByRole("button", { name: /^WSL / });
      if (memory) await expect(wsl).toBeVisible();
      else await expect(wsl).toBeHidden();
      const version = footer.getByText(/^데몬 \d/);
      const [bar, cell] = [await box(footer), await box(version)];
      expect(cell.x + cell.width, "daemon version ends inside the bar").toBeLessThanOrEqual(bar.x + bar.width + 0.5);
      expect(
        await version.evaluate((node) => ({
          shrink: getComputedStyle(node).flexShrink,
          whole: node.scrollWidth <= node.clientWidth,
        })),
        "daemon version",
      ).toEqual({ shrink: "0", whole: true });
      expect(await footer.evaluate((node) => node.scrollWidth <= node.clientWidth), "bar fits its width").toBe(true);
    });
  }
});

test("실행 화면을 바꿔도 첫 버튼의 위치와 콘텐츠 모서리 여백이 유지된다", async ({ page, stack }) => {
  await page.goto(at("/runs", stack.gatewayUrl));
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  // This window is too narrow for a list beside the body until it is asked for.
  const openSystemPane = async () => {
    await page.getByRole("button", { name: "목록 펼치기" }).click();
    await page.getByRole("button", { name: "시스템 상태", exact: true }).click();
  };
  await openSystemPane();
  const nav = page.getByRole("navigation", { name: "시스템 상태" });
  const first = nav.getByRole("button", { name: "포트 목록" });
  await expect(first).toBeVisible();
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  const start = await box(first);
  const main = await box(page.getByRole("main"));
  expect(start.x).toBeGreaterThan(main.x);
  expect(start.y).toBeGreaterThan(main.y);

  const projectId = await stack.gammaProjectId();
  for (const selected of [false, true]) {
    if (selected) {
      await page.goto(at(`/runs?projectId=${projectId}`, stack.gatewayUrl));
      await expect(page.getByRole("button", { name: "프로젝트 전환" })).toHaveText(/gamma/);
      await openSystemPane();
    }
    for (const name of ["WSL 리소스", "포트 목록"]) {
      await nav.getByRole("button", { name }).click();
      await expect(nav.getByRole("button", { name })).toHaveAttribute("aria-current", "page");
      const current = await box(first);
      expect(current.x).toBeCloseTo(start.x, 0);
      expect(current.y).toBeCloseTo(start.y, 0);
    }
  }
});

test("title bar keeps new terminal and its menu inside the window at each UI scale", async ({ page, stack }) => {
  test.slow();
  mkdirSync(join(stack.home, "projects", LONG), { recursive: true });
  const { id } = await stack.rpc("projects.add", { path: join(stack.home, "projects", LONG) });
  await page.addInitScript(
    (id) => localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 })),
    id,
  );
  const bar = page.getByRole("banner");
  for (const scale of [1, 1.25, 1.5]) {
    await test.step(`UI scale ${scale * 100}%`, async () => {
      await showScale(page, at("/agents", stack.gatewayUrl), scale);
      await expect(bar.getByRole("button", { name: "프로젝트 전환" })).toHaveAttribute("title", LONG);
      for (const name of ["프로젝트 전환", "새 터미널", "새 터미널 메뉴", "명령 팔레트 열기"]) {
        const button = bar.getByRole("button", { name, exact: true });
        await expect(button).toBeVisible();
        expectInside(await box(button), name);
      }
      expect(await bar.evaluate((node) => node.scrollWidth <= node.clientWidth), "bar fits its width").toBe(true);
      // Narrow title bars drop the shortcut; the button keeps its name.
      const keys = bar.getByRole("button", { name: "새 터미널", exact: true }).locator("kbd");
      await expect(keys).toBeVisible({ visible: scale === 1 });
    });
  }
});

test("목록은 메뉴와 대화상자가 열려도 보이고, 닫히면 초점이 행의 메뉴 단추로 돌아간다", async ({ page, stack }) => {
  // Below 1100 px the list is collapsed.
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(at("/terminal?renderer=dom", stack.gatewayUrl));
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.getByRole("button", { name: "새 터미널", exact: true }).click();
  await expect(page.locator("[data-workbench] .xterm-rows")).toBeVisible();
  // An open popup hides the list from role queries.
  const row = page.locator("[data-terminal-list-session]");
  const more = row.getByRole("button", { name: / 메뉴$/ });
  await more.click();
  await expect(page.getByRole("menu")).toBeVisible();
  await expect(row).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toBeHidden();
  await page.keyboard.press("Control+Shift+O");
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(row).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await more.click();
  await page.getByRole("menuitem", { name: "프로젝트 연결 바꾸기…" }).click();
  await expect(page.getByRole("dialog", { name: "프로젝트 연결 바꾸기" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(more).toBeFocused();
});

test("a narrow agent pane puts the changed files above the diff", async ({ page, stack }) => {
  const id = await stack.waitingAgent("Narrow one");
  writeFileSync(join((await stack.rpc("agents.get", { id })).worktreePath as string, "narrow.txt"), "one line\n");
  await page.setViewportSize({ width: 470, height: 800 });
  await page.goto(at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl));
  const detail = page.getByRole("article", { name: "에이전트 작업 상세" });
  await detail.getByRole("tab", { name: "변경", exact: true }).click();
  const files = detail.locator('[class*="_files_"]');
  await expect(files).toContainText("narrow.txt");
  const pane = await box(page.locator(`[data-pane-target="agent:${id}"]`));
  expect(pane.width, "pane width").toBeLessThan(560);
  const [list, patch] = [await box(files), await box(detail.locator('[class*="_patch_"]'))];
  expect(list.y + list.height, "files end above the diff").toBeLessThanOrEqual(patch.y + 0.5);
  expect(Math.abs(patch.width - list.width), "the diff takes the whole width").toBeLessThanOrEqual(1);
  expect(Math.abs(pane.width - patch.width), "the diff is as wide as the pane").toBeLessThanOrEqual(40);
});

test("split panes keep their controls inside at each UI scale", async ({ page, stack }) => {
  test.slow();
  const taskId = await stack.waitingAgent();
  mkdirSync(join(stack.home, "notes"), { recursive: true });
  const names = Array.from({ length: 6 }, (_, index) => `a-note-with-a-long-enough-title-${index}`);
  for (const name of names) writeFileSync(join(stack.home, "notes", `${name}.md`), `${name}\n`);
  const agent = page.locator(`[data-workbench] [data-pane-target="agent:${taskId}"]`);
  const note = page.locator('[data-workbench] [data-pane-target^="document:"]');
  const list = page.getByRole("complementary", { name: "목록" });
  const activity = (name: string) =>
    page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name, exact: true });
  const tabs = page.getByRole("tablist", { name: "열린 탭" });
  const fold = () => expect(list).not.toBeInViewport();

  await showScale(page, at(`/agents?id=${taskId}&renderer=dom`, stack.gatewayUrl), 1);
  await expect(agent).toBeVisible();
  // The list is collapsed at this width: its activity bar button unfolds it.
  await fold();
  await activity("노트").click();
  await expect(list).toBeInViewport();
  await list.getByRole("button", { name: `${names[0]} 메뉴`, exact: true }).click();
  await page.getByRole("menuitem", { name: "현재 칸 오른쪽으로" }).click();
  await expect(note.getByRole("textbox", { name: "노트 편집기" })).toBeVisible();

  for (const scale of [1, 1.5]) {
    await test.step(`UI scale ${scale * 100}%`, async () => {
      await showScale(page, at("/agents?renderer=dom", stack.gatewayUrl), scale);
      await expect(agent).toBeVisible();
      await expect(note).toBeVisible();
      expectInside(await box(page.getByRole("button", { name: "새 탭", exact: true })), "[새 탭]");
      const send = agent.getByRole("button", { name: /^보내기/ });
      await send.scrollIntoViewIfNeeded();
      await inside(send, agent, "[보내기]");
      for (const shown of [agent, note]) {
        const more = shown.getByRole("button", { name: /칸 메뉴$/ });
        await inside(more, shown, "칸 메뉴 단추");
        await more.click();
        const menu = page.getByRole("menu");
        await expect(menu).toBeVisible();
        expectInside(await box(menu), "칸 메뉴");
        await page.keyboard.press("Escape");
        await expect(menu).toBeHidden();
      }
      // Opening an item folds the list again and goes into its pane.
      await activity("에이전트").click();
      await expect(list).toBeInViewport();
      await list
        .getByRole("button")
        .filter({ has: page.getByText("Waiting one", { exact: true }) })
        .first()
        .dblclick();
      await fold();
      await expect.poll(() => agent.evaluate((node) => node.contains(document.activeElement))).toBe(true);
    });
  }

  // 640×400 CSS px from here: what only a browser can show about the tabs and panes.
  const frame = (shown: Locator) =>
    shown.evaluate((node) => {
      const style = getComputedStyle(node);
      return { width: style.borderTopWidth, color: style.borderTopColor };
    });
  const [current, other] = [await frame(agent), await frame(note)];
  expect(current.width).toBe("2px");
  expect(current.color).not.toBe(other.color);
  await page.emulateMedia({ forcedColors: "active" });
  const system = (name: string) =>
    page.evaluate((name) => {
      const probe = document.createElement("span");
      probe.style.color = name;
      document.body.append(probe);
      const color = getComputedStyle(probe).color;
      probe.remove();
      return color;
    }, name);
  expect((await frame(agent)).color, "current pane, forced colours").toBe(await system("Highlight"));
  expect((await frame(note)).color, "other pane, forced colours").toBe(await system("Canvas"));
  await page.emulateMedia({ forcedColors: "none" });

  // More tabs than the row holds. The last one is only previewed.
  await activity("노트").click();
  for (const name of names.slice(1, -1)) {
    await list.getByRole("button", { name: `${name} 메뉴`, exact: true }).click();
    await page.getByRole("menuitem", { name: "새 탭에서 열기" }).click();
    await activity("노트").click();
    await expect(list).toBeInViewport();
  }
  await list.locator(`button[title="${names.at(-1)}.md"]`).click();
  const preview = tabs.getByRole("tab", { name: names.at(-1) });
  await expect(preview).toHaveAttribute("aria-selected", "true");
  await expect(preview.getByText(names.at(-1) as string)).toHaveCSS("font-style", "italic");
  await expect(tabs.getByRole("tab").first().locator("span").nth(1)).toHaveCSS("font-style", "normal");
  // Pressing a section never folds its list: the row is measured beside it.
  await activity("노트").click();
  const scrolled = () => tabs.evaluate((node) => ({ at: node.scrollLeft, more: node.scrollWidth - node.clientWidth }));
  expect((await scrolled()).more).toBeGreaterThan(0);
  await tabs.evaluate((node) => {
    node.scrollLeft = 0;
  });
  await tabs.hover();
  await page.mouse.wheel(0, 200);
  await expect.poll(async () => (await scrolled()).at).toBeGreaterThan(0);
  expectInside(await box(page.getByRole("button", { name: "새 탭", exact: true })), "[새 탭] beside a full row");
});

test("a conversation keeps its parts in the smallest window and in half a pane", async ({ page, stack }) => {
  test.slow();
  useWords(stack);
  const folder = join(stack.home, "talk");
  const id = await startChat(stack, folder, "Small talk", "run: touch a.txt");
  mkdirSync(join(stack.home, "notes"), { recursive: true });
  writeFileSync(join(stack.home, "notes", "beside.md"), "beside\n");
  const chat = page.locator(`[data-workbench] [data-pane-target="agent:${id}"]`);
  const note = page.locator('[data-workbench] [data-pane-target^="document:"]');
  const list = chat.getByRole("log", { name: "대화" });
  const card = list.getByRole("article", { name: "승인 요청" });
  const request = chat.getByRole("button", { name: "요청 보기" });
  const composer = chat.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
  const queue = chat.getByRole("list", { name: "전송 예약" });
  const send = chat.getByRole("button", { name: /^전송 예약/ });
  const about = chat.getByRole("button", { name: "작업 정보" });
  const more = chat.getByRole("button", { name: "더 보기", exact: true });
  const url = at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl);

  await showScale(page, url, 1);
  await expect(request).toBeVisible();
  for (const [index, text] of ["first", "second"].entries()) {
    await composer.click();
    await page.keyboard.type(text);
    await page.keyboard.press("Control+Enter");
    await expect(queue.getByRole("listitem")).toHaveCount(index + 1);
  }

  for (const scale of [1, 1.5]) {
    await test.step(`UI scale ${scale * 100}%`, async () => {
      await showScale(page, url, scale);
      await expect(queue.getByRole("listitem")).toHaveCount(2);
      await expect(card).toBeVisible();
      await expect(about).toHaveAttribute("aria-expanded", "false");
      await expect(more).toBeHidden();
      expect((await box(list)).height, "list").toBeGreaterThanOrEqual(64 * scale - 0.5);
      for (const [part, name] of [
        [request, "[요청 보기]"],
        [composer, "composer"],
        [send, "[전송 예약]"],
      ] as const)
        await inside(part, chat, name);
      for (const part of [list, queue, chat.getByRole("region", { name: "예약 목록" }), composer.locator("..")])
        expect(await part.evaluate((node) => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(0);

      await composer.focus();
      await page.keyboard.press("Shift+Tab");
      await expect(request).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(card).toBeFocused();
      const [shown, frame] = [await box(card), await box(list)];
      expect(shown.y, "card: top").toBeGreaterThanOrEqual(frame.y - 0.5);
      expect(shown.y, "card: top").toBeLessThan(frame.y + frame.height);
      await page.keyboard.press("Tab");
      const first = card.getByRole("button").first();
      await expect(first).toBeFocused();
      await inside(first, list, "first button of the card");
      await page.keyboard.press("Escape");
      await expect(composer).toBeFocused();

      await about.focus();
      await page.keyboard.press("Enter");
      await expect(about).toBeFocused();
      await expect(more).toBeVisible();
      await expectHit(more, "[더 보기]");
      await about.press("Enter");
      await expect(more).toBeHidden();

      await page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name: "노트", exact: true }).click();
      const notes = page.getByRole("complementary", { name: "목록" });
      await notes.getByRole("button", { name: "beside 메뉴", exact: true }).click();
      await page.getByRole("menuitem", { name: "현재 칸 오른쪽으로" }).click();
      await expect(note.getByRole("textbox", { name: "노트 편집기" })).toBeVisible();
      await inside(composer, chat, "composer in half a pane");
      await inside(send, chat, "[전송 예약] in half a pane");
      const [field, button] = [await box(composer), await box(send)];
      expect(button.y, "[전송 예약] under the composer").toBeGreaterThanOrEqual(field.y + field.height - 0.5);
      const [words, ask] = [await box(chat.getByText(/^답을 기다리는 요청/)), await box(request)];
      expect(ask.y, "[요청 보기] under its words").toBeGreaterThanOrEqual(words.y + words.height - 0.5);

      // What is said of a locked button covers none, whichever way the focus goes.
      const head = chat.getByRole("group", { name: "대화 설정" }).locator("..");
      await head.getByRole("button", { name: "문맥 압축" }).press("Enter");
      await inside(head.getByText("답변이 끝난 뒤에 쓸 수 있습니다."), head, "what is said in the head");
      const buttons = await head.getByRole("button").all();
      for (const key of ["Tab", "Shift+Tab"]) {
        await buttons[0]!.focus();
        for (const each of buttons) {
          await expect(each).toBeFocused();
          await expectHit(each, `${await each.textContent()} after ${key}`);
          await page.keyboard.press(key);
        }
        buttons.reverse();
      }
      await note.getByRole("button", { name: /칸 닫기$/ }).click();
      await expect(note).toBeHidden();
    });
  }

  await composer.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Enter");
  await expect(card).toBeFocused();
  await page.keyboard.press("Tab");
  const allow = card.getByRole("button", { name: "이번만 허용" });
  await expect(allow).toBeFocused();
  // Held back until it has stood for a while.
  await expect(allow).not.toHaveAttribute("aria-disabled");
  await page.keyboard.press("Enter");
  await expect.poll(() => existsSync(join(folder, "a.txt"))).toBe(true);
});

test("in a low pane the keyboard stops a growing answer", async ({ page, stack }) => {
  useWords(stack);
  const id = await startChat(stack, join(stack.home, "talk"), "Small talk", "slow: 240");
  const chat = page.locator(`[data-workbench] [data-pane-target="agent:${id}"]`);
  const about = chat.getByRole("button", { name: "작업 정보" });
  await showScale(page, at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl), 1.5);
  // Another height does not lose the focus.
  await about.focus();
  await page.setViewportSize({ ...WINDOW, height: 1080 });
  await expect(chat.getByRole("button", { name: "제목 고치기" })).toBeFocused();
  await page.setViewportSize(WINDOW);
  await expect(about).toBeFocused();
  const list = chat.getByRole("log", { name: "대화" });
  const stop = chat.getByRole("button", { name: "중단", exact: true });
  await chat.getByRole("textbox", { name: "에이전트에게 보낼 지시" }).focus();
  await page.keyboard.press("Shift+Tab");
  await expect(list).not.toHaveText((await list.textContent())!);
  await expect(stop).toBeFocused();
  await expectHit(stop, "[중단]");
  await page.keyboard.press("Enter");
  await expect(list.getByText("답변을 중단했습니다")).toBeVisible();
});
