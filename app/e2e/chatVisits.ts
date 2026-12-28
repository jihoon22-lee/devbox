/** Steps of chat.spec.ts that visit the start form, a file, or a past conversation. */
import { createHash } from "node:crypto";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { answered, begin, chatUrl, composer, log, send } from "./chatScreen";
import { CHAT_TOOLS, type ChatTool, instructions, type Received } from "./chatTools";
import { useWords as prepareWords } from "./measure";
import { expect, type Stack, test } from "./support";

const button = (where: Page | Locator, name: string) => where.getByRole("button", { name, exact: true });
const past = (page: Page) => page.getByRole("group", { name: "지난 대화" });
async function selected(page: Page) {
  const pane = page.locator('[data-pane-target^="agent:"][data-active]');
  return (await pane.getAttribute("data-pane-target"))!.slice("agent:".length);
}

async function form(page: Page, stack: Stack) {
  await stack.agentsPage(page);
  expect((await stack.rpc("projects.list", {})).items).toEqual([]);
  await page.keyboard.press("Control+Shift+N");
  const start = page.getByRole("dialog", { name: "새 에이전트 작업" });
  await start.getByRole("radio", { name: "독립 폴더", exact: true }).check();
  return start;
}

export async function startAfterSwitch(page: Page, stack: Stack, tool: ChatTool) {
  const before = CHAT_TOOLS.find((other) => other !== tool && other.settings.wide && other.name !== "synthetic")!;
  before.prepare(stack);
  tool.prepare(stack);
  const start = await form(page, stack);
  const pick = async (profile: string) => {
    await start.getByRole("combobox", { name: "도구", exact: true }).click();
    await page.getByRole("option", { name: profile, exact: true }).click();
    await expect(start.getByRole("combobox", { name: "도구", exact: true })).toHaveText(profile);
    await start.getByText("Devbox에서 지시하고 답을 봅니다.").waitFor();
  };
  await pick(before.profile);
  await start.getByText("자세히", { exact: true }).click();
  for (const [name, value] of [
    ["모델", before.settings.second],
    ["권한", before.settings.wide!],
  ] as const) {
    await start.getByRole("button", { name: new RegExp(`^${name} `) }).click();
    await page.getByRole("menuitemradio", { name: new RegExp(`^${value}( |$)`) }).click();
    await expect(start.getByRole("button", { name: new RegExp(`^${name} `) })).toHaveText(value);
  }
  await pick(tool.profile);
  await expect(start.getByRole("button", { name: /^(모델|권한) 도구 설정대로$/ })).toHaveCount(2);
  await start.getByLabel("제목", { exact: true }).fill("one");
  await start.getByLabel("지시문", { exact: true }).fill("hello");
  await button(start, "시작").click();
  await answered(page, "hello");
  const task = await stack.rpc("agents.get", { id: await selected(page) });
  return task.workdir;
}

export async function changedLine(page: Page, folder: string, received: () => Received[]) {
  const file = join(folder, "memo.txt");
  writeFileSync(file, "첫째\n고른 내용\n셋째\n");
  await page.getByRole("tab", { name: "파일", exact: true }).click();
  await page.getByRole("button", { name: /memo\.txt/ }).click();
  const code = page.getByRole("textbox", { name: "memo.txt" });
  await code.press("Control+Home");
  await code.press("ArrowDown");
  await code.press("Shift+End");
  await button(page, "지시에 인용").click();
  await expect(composer(page)).toBeVisible();
  writeFileSync(file, "첫째\n다른 내용\n셋째\n");
  const before = instructions(received());
  await send(page, "어때요?");
  const changed = page.getByRole("dialog", { name: "인용한 뒤 바뀐 내용이 있습니다" });
  await expect(changed).toContainText("memo.txt 2줄");
  expect(instructions(received())).toEqual(before);
  await button(changed, "그때 내용으로 보내기").click();
  await expect
    .poll(() => instructions(received()))
    .toEqual([...before, "어때요?\n\n[인용 1] memo.txt 2줄 (인용한 때의 내용. 지금은 바뀌었음)\n```\n고른 내용\n```"]);
}

export async function pasteImage(page: Page) {
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
  const bytes = Buffer.from(png, "base64");
  const digest = createHash("sha256").update(bytes).digest("hex").slice(0, 12);
  await composer(page).evaluate((box, png) => {
    const clipboardData = new DataTransfer();
    const bytes = Uint8Array.from(atob(png), (ch) => ch.charCodeAt(0));
    clipboardData.items.add(new File([bytes], "dot.png", { type: "image/png" }));
    box.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
  }, png);
  await expect(page.locator('[data-image][data-state="ready"]')).toContainText("dot.png");
  await send(page, "images");
  await expect(log(page)).toContainText(`그림 1: ${bytes.length} ${digest}`);
  await page.reload();
  const image = log(page).getByRole("img", { name: "dot.png" });
  await expect(image).toHaveAttribute("src", `data:image/png;base64,${png}`);
  await expect(image).toHaveJSProperty("naturalWidth", 1);
}

async function finish(page: Page) {
  const detail = page.getByRole("article", { name: "에이전트 작업 상세" });
  await button(detail, "작업 정보").click();
  await button(detail, "더 보기").click();
  await page.getByRole("menuitem", { name: "세션 끝내기", exact: true }).click();
  await button(page.getByRole("dialog"), "세션 끝내기").click();
  await expect(past(page)).toBeVisible();
}

async function search(page: Page, stack: Stack) {
  const start = await form(page, stack);
  await start.getByLabel("지시문", { exact: true }).fill("many: 120");
  await button(start, "시작").click();
  await answered(page, "many: 120");
  const id = await selected(page);
  await finish(page);
  await button(page, "지난 대화").click();
  await page.getByRole("searchbox", { name: "찾는 말" }).fill("행 42");
  await page.locator('[data-found="answer"]').filter({ hasText: "행 42" }).click();
  await expect(log(page).getByText("행 42", { exact: true })).toBeInViewport();
  await expect(composer(page)).toHaveCount(0);
  return id;
}

async function closed(stack: Stack, tool: ChatTool) {
  const id = await begin(stack, tool, join(stack.home, "one"), "one", "hello");
  await expect.poll(async () => (await stack.rpc("agents.get", { id })).state).toBe("idle");
  await stack.rpc("agents.close", { id, stopRunning: false });
  return id;
}

export async function pastJourney(page: Page, stack: Stack, tool: ChatTool) {
  const whole = tool.name === "synthetic";
  // Keep the same models for the synthetic probe and the conversation it opens.
  if (whole) prepareWords(stack);
  else tool.prepare(stack);
  const id = whole ? await test.step("find a Korean answer", () => search(page, stack)) : await closed(stack, tool);
  const other = await page.context().newPage();
  const windows = [page, other];
  await test.step("carry on together", async () => {
    for (const window of windows) {
      if (window.url() === "about:blank") await window.goto(chatUrl(stack, id));
      await button(past(window), "이어서 하기").click();
      const form = window.getByRole("dialog", { name: "이어서 하기" });
      const saved = button(window, "초안 열기");
      await expect(form.or(saved)).toBeVisible();
      if (await saved.isVisible()) await saved.click();
      // A running tool can report an effort that its start-time model list does not offer.
      await expect(form.getByText("Devbox에서 지시하고 답을 봅니다.")).toBeVisible();
      const unavailable = form.getByRole("button", { name: /^추론 수준 /, description: /지금 고를 수 없습니다/ });
      if (await unavailable.isVisible()) {
        await unavailable.click();
        await window.getByRole("menuitemradio", { name: /^도구 설정대로/ }).click();
      }
      await expect(button(form, "시작")).toBeEnabled();
    }
    await Promise.all(windows.map((window) => button(window.getByRole("dialog"), "시작").click()));
    // One window may have saved its empty start draft before the other submits.
    const conflict = (window: Page) => window.getByRole("dialog", { name: "쓰던 초안을 바꿀까요?" });
    for (const window of windows) await expect(composer(window).or(conflict(window))).toBeVisible();
    for (const window of windows) {
      if (!(await conflict(window).isVisible())) continue;
      await button(conflict(window), "바꾸기").click();
      await button(window.getByRole("dialog"), "시작").click();
      await expect(composer(window)).toBeVisible();
    }
    const next = await selected(page);
    expect(await selected(other)).toBe(next);
    expect((await stack.rpc("agents.get", { id: next })).continues).toBe(id);
    await send(page, "이어서");
    for (const window of windows) await answered(window, "이어서");
  });
  if (whole)
    await test.step("delete the continued task while the other window reads it", async () => {
      await finish(page);
      await expect(past(other)).toBeVisible();
      await button(past(page), "더 보기").click();
      await page.getByRole("menuitem", { name: "기록 지우기" }).click();
      await button(page.getByRole("dialog"), "기록 지우기").click();
      await expect(other.getByText("기록을 지운 작업입니다.", { exact: true })).toBeVisible();
    });
}
