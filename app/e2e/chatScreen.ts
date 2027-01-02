/** What the specs of the conversation screen do with it. */
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import type { ChatTool } from "./chatTools";
import { startChat } from "./measure";
import { expect, type Stack } from "./support";

export const log = (page: Page) => page.getByRole("log", { name: "대화" });
export const composer = (page: Page) => page.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
export const toEnd = (page: Page) => page.getByRole("button", { name: /^(새 답변 보기|맨 아래로)$/ });

/** Starts a conversation in a folder of its own, without a project. */
export async function begin(stack: Stack, tool: ChatTool, folder: string, title: string, prompt: string) {
  const { items } = await stack.rpc("agents.profiles", {});
  return startChat(stack, folder, title, prompt, items.find(({ label }) => label === tool.profile)!.id);
}

export const chatUrl = (stack: Stack, id: string) =>
  `/agents?id=${id}&gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`;

export async function openChat(page: Page, stack: Stack, id: string) {
  await page.goto(chatUrl(stack, id));
  await composer(page).waitFor();
}

/** The conversation in a window of its own. */
export async function popOut(page: Page): Promise<Page> {
  const opened = page.waitForEvent("popup");
  await page.getByRole("button", { name: "새 창으로", exact: true }).click();
  const popup = await opened;
  await popup.waitForURL("**/popout/agent/*?*");
  await composer(popup).waitFor();
  return popup;
}

export async function send(page: Page, text: string) {
  await composer(page).fill(text);
  await composer(page).press("Control+Enter");
}

/** Resolves once `button` has taken a press for `ms` at one place, and with false if it was drawn anew. */
const stands = (button: Element, ms: number) =>
  new Promise<boolean>((done) => {
    let since = performance.now();
    let before = button.getBoundingClientRect();
    const look = () => {
      if (!button.isConnected) return done(false);
      const now = button.getBoundingClientRect();
      const moved = Math.abs(now.x - before.x) >= 1 || Math.abs(now.y - before.y) >= 1;
      if (moved || button.getAttribute("aria-disabled") === "true") [since, before] = [performance.now(), now];
      if (performance.now() - since >= ms) return done(true);
      setTimeout(look, 20);
    };
    look();
  });
/**
 * Presses a button that gives a permission, so that the press counts. One that has moved takes none for 500 ms, and
 * says so up to 100 ms late (`useStillness.ts`): that it is not disabled is not enough.
 */
export async function pressAllow(button: Locator, press = () => button.click()) {
  // A press would scroll it into view, and that is a move.
  await button.scrollIntoViewIfNeeded();
  while (!(await button.evaluate(stands, 600)));
  await press();
}

const taskList = (page: Page) =>
  page.getByRole("complementary", { name: "목록", exact: true }).locator("[data-agent-list]");

/** The row of a task in the list beside the panes. */
export const taskRow = (page: Page, title: string) =>
  taskList(page)
    .locator("section > [data-state]")
    .getByRole("button")
    .filter({ has: page.getByText(title, { exact: true }) });

/** An RPC start in another client leaves the current task selected. Reveal the arrival before choosing it. */
export async function incomingChat(
  page: Page,
  current: string,
  title: string,
  start: (title: string) => Promise<string>,
) {
  const list = taskList(page);
  const status = (hasText: RegExp) => list.getByRole("status").filter({ hasText });
  const selected = taskRow(page, current);
  const incoming = taskRow(page, title);
  await expect(selected).toHaveAttribute("aria-current", "true");
  await expect(status(/^순서 고정 중$/)).toBeVisible();
  const id = await start(title);
  await expect(status(/^새 항목 1개$/)).toBeVisible();
  await expect(incoming).toHaveCount(0);
  await expect(selected).toHaveAttribute("aria-current", "true");
  await list.getByRole("button", { name: "정렬 재개", exact: true }).click();
  await expect(status(/^자동 정렬 중$/)).toBeVisible();
  await expect(incoming).toBeVisible();
  await expect(selected).toHaveAttribute("aria-current", "true");
  return {
    id,
    async select() {
      await incoming.click();
      await expect(incoming).toHaveAttribute("aria-current", "true");
      await expect(page.locator(`[data-pane-target="agent:${id}"][data-active]`)).toBeVisible();
    },
  };
}

/** Every turn that ends well says at last what it was asked for. */
export const answered = (page: Page, text: string) => log(page).getByText(`echo: ${text}`, { exact: true }).waitFor();

/** Writes what `say: <name>` says: the head at once, then the tail with `every` ms between. */
export function writeSaid(folder: string, name: string, said: { head: string; tail?: string[]; every?: number }) {
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, name), JSON.stringify({ tail: [], every: 0, ...said }));
}

/** One turn of the wheel, up to the frame in which the list moves. */
async function wheel(page: Page, by: number) {
  const list = log(page);
  const before = await list.evaluate((el) => el.scrollTop);
  await page.mouse.wheel(0, by);
  await list.evaluate(async (el, before) => {
    while (el.scrollTop === before) await new Promise(requestAnimationFrame);
  }, before);
}

/** Turns the wheel where the pointer is, until a text is out of the list by about as much as one turn. */
export async function wheelOut(page: Page, text: string, way: "up" | "down") {
  const list = log(page);
  const { height } = (await list.boundingBox())!;
  const row = list.getByText(text, { exact: true });
  const seen = () =>
    row.evaluate((el) => {
      const [view, at] = [el.closest('[role="log"]')!.getBoundingClientRect(), el.getBoundingClientRect()];
      return at.bottom > view.top && at.top < view.bottom;
    });
  for (let more = 1; more > 0; ) {
    if (!(await seen())) more--;
    await wheel(page, (way === "up" ? -0.8 : 0.8) * height);
  }
}

/** Turns the wheel over the conversation until a row's whole text is on the screen. `way`: where to look for it first. */
export async function wheelTo(page: Page, text: string, way: "up" | "down") {
  const list = log(page);
  await list.hover();
  for (;;) {
    const by = await list.evaluate(
      async (el, { text, way }) => {
        // Not before the last turn of the wheel is over.
        for (let last = Number.NaN; last !== el.scrollTop; ) {
          last = el.scrollTop;
          await new Promise(requestAnimationFrame);
          await new Promise(requestAnimationFrame);
        }
        const view = el.getBoundingClientRect();
        const same = (node: Node) => (node.nodeValue === text ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP);
        const at = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, same).nextNode()?.parentElement;
        if (at) {
          const { top, bottom } = at.getBoundingClientRect();
          return top > view.top && bottom < view.bottom ? 0 : top - view.top - view.height / 2;
        }
        // The rows of `many:` have numbers, all about as high as the ones that are drawn.
        const number = (from: string | null) => Number(/행 (\d+)/.exec(from ?? "")?.[1]);
        const rows = [...el.querySelectorAll("[data-row]")].filter((row) => number(row.textContent));
        const near = way === "up" ? rows[0] : rows.at(-1);
        const step = number(text) && near ? (number(text) - number(near.textContent)) * near.clientHeight : 0;
        return step || (way === "up" ? -0.8 : 0.8) * view.height;
      },
      { text, way },
    );
    if (!by) return;
    await wheel(page, by);
  }
}
