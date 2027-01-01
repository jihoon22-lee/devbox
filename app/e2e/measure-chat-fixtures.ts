import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import { installSeen, WAIT_MS } from "./measure";
import { expect, type Stack } from "./support";

const COMPOSER = '[aria-label="에이전트에게 보낼 지시"]';

const list = (page: Page) => page.getByRole("complementary", { name: "목록" });
const row = (page: Page, title: string) =>
  list(page)
    .getByRole("button")
    .filter({ has: page.getByText(title, { exact: true }) })
    .first();
const log = (page: Page, id: string) => page.locator(`[data-pane-target="agent:${id}"] [role="log"]`);
const composer = (page: Page, id: string) => page.locator(`[data-pane-target="agent:${id}"] ${COMPOSER}`);

async function open(page: Page, stack: Stack) {
  await page.addInitScript(installSeen);
  await page.goto(`/agents?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
}

async function idle(stack: Stack, id: string, timeout = WAIT_MS) {
  await expect.poll(async () => (await stack.rpc("agents.get", { id })).state, { timeout }).toBe("idle");
}

async function show(page: Page, id: string, title: string, text: string) {
  await row(page, title).click();
  await expect(log(page, id).getByText(text, { exact: true })).toBeVisible({ timeout: WAIT_MS });
}

/** An RPC start after a selection can be held. The first task and older builds appear directly. */
export async function showIncoming(page: Page, id: string, title: string, text: string) {
  const pending = list(page)
    .getByRole("status")
    .filter({ hasText: /^새 항목 1개$/ });
  await expect(row(page, title).or(pending)).toBeVisible({ timeout: WAIT_MS });
  if (await pending.isVisible()) await list(page).getByRole("button", { name: "정렬 재개", exact: true }).click();
  await show(page, id, title, text);
}

async function submit(stack: Stack, id: string, text: string) {
  const generation = (await stack.rpc("agents.conversation", { id })).generation;
  const content = { type: "text" as const, text };
  await stack.rpc("agents.submit", { id, requestId: randomUUID(), generation, content, how: { type: "send" } });
}

/** `bytes` of text in one shape, and what a later piece says to go on in it. */
const SHAPES: Record<string, { head: (bytes: number) => string; piece: (mark: string) => string }> = {
  mixed: {
    head: (bytes) =>
      filled(
        bytes,
        (n) =>
          `## 제목 ${n}\n\nSome words of a paragraph with a \`code\` part.\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\`\`\`\nlet x = ${n};\n\`\`\`\n\n`,
      ),
    piece: (mark) => `\n\n${mark}`,
  },
  list: { head: (bytes) => filled(bytes, (n) => `- item ${n} of one long list\n`), piece: (mark) => `- ${mark}\n` },
  table: {
    head: (bytes) => `| n | name | note |\n|---|---|---|\n${filled(bytes, (n) => `| ${n} | name | a note |\n`)}`,
    piece: (mark) => `| ${mark} | name | a note |\n`,
  },
  code: { head: (bytes) => `\`\`\`\n${filled(bytes, (n) => `let line_${n} = ${n};\n`)}`, piece: (mark) => `${mark}\n` },
  paragraph: { head: (bytes) => filled(bytes, (n) => `word ${n} `), piece: (mark) => ` ${mark}` },
};

function filled(bytes: number, block: (n: number) => string) {
  const parts: string[] = [];
  for (let n = 0, size = 0; size < bytes; n++) {
    const part = block(n);
    parts.push(part);
    size += Buffer.byteLength(part);
  }
  return Buffer.from(parts.join("")).subarray(0, bytes).toString().replace(/�+$/, "");
}

/** The time from the click until the last row is in sight and the composer takes text. */
const openedAfterClick = (page: Page, id: string, text: string) =>
  page.evaluate(
    async ({ pane, box, text, wait }) => {
      window.chatPressedAt = 0;
      const at = await window.seen(() => {
        if (!window.chatPressedAt) return;
        const control = document.querySelector<HTMLElement>(pane + " " + box);
        if (!control?.isContentEditable) return;
        return { root: document.querySelector(pane + ' [role="log"]'), text, control };
      }, wait);
      return at === null ? null : at - window.chatPressedAt;
    },
    { pane: `[data-pane-target="agent:${id}"]`, box: COMPOSER, text, wait: WAIT_MS },
  );

export { COMPOSER, composer, idle, list, log, open, openedAfterClick, row, SHAPES, show, submit };
