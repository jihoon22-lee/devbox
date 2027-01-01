/** Which parts of a conversation are in view, in the smallest window and in half a pane. */
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { at, box, expectHit, expectReach, inside } from "./boxes";
import { pressAllow, toEnd } from "./chatScreen";
import { startChat, useWords } from "./measure";
import { expect, type Stack, showScale, test } from "./support";

// The smallest main window (tauri.conf.json minWidth/minHeight); 150% leaves 640×400 CSS px.
const WINDOW = { width: 960, height: 600 };
test.use({ viewport: WINDOW });

/** The parts of the conversation `id`, whose first instruction makes the tool ask. */
function partsOf(page: Page, id: string) {
  const chat = page.locator(`[data-workbench] [data-pane-target="agent:${id}"]`);
  const list = chat.getByRole("log", { name: "대화" });
  const card = list.getByRole("article", { name: "승인 요청" });
  return {
    chat,
    list,
    card,
    answers: card.locator("[data-answers]"),
    composer: chat.getByRole("textbox", { name: "에이전트에게 보낼 지시" }),
    send: chat.getByRole("button", { name: /^전송 예약 Ctrl/ }),
    request: chat.getByRole("button", { name: "요청 보기" }),
    waiting: chat.getByRole("list", { name: "전송 예약" }).getByRole("listitem"),
    settings: chat.getByRole("group", { name: "대화 설정" }),
    about: chat.getByRole("button", { name: "작업 정보" }),
    note: page.locator('[data-workbench] [data-pane-target^="document:"]'),
  };
}
type Parts = ReturnType<typeof partsOf>;

async function reserve(page: Page, { composer, waiting, request }: Parts, ...texts: string[]) {
  await expect(request).toBeVisible();
  for (const [index, text] of texts.entries()) {
    await composer.click();
    await page.keyboard.type(text);
    await page.keyboard.press("Control+Enter");
    await expect(waiting).toHaveCount(index + 1);
  }
}
function writeNote(stack: Stack) {
  mkdirSync(join(stack.home, "notes"), { recursive: true });
  writeFileSync(join(stack.home, "notes", "beside.md"), "beside\n");
}
/** The conversation gets half of the window. */
async function openNoteBeside(page: Page, { note }: Parts) {
  await page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name: "노트", exact: true }).click();
  const notes = page.getByRole("complementary", { name: "목록" });
  await notes.getByRole("button", { name: "beside 메뉴", exact: true }).click();
  await page.getByRole("menuitem", { name: "현재 칸 오른쪽으로" }).click();
  await expect(note.getByRole("textbox", { name: "노트 편집기" })).toBeVisible();
}

test("a narrow conversation keeps the first instruction readable and all replay actions reachable", async ({
  page,
  stack,
}) => {
  test.slow();
  useWords(stack);
  const prompt = "분리 창에서도 읽을 수 있는 첫 번째 지시입니다";
  const id = await startChat(stack, join(stack.home, "actions"), "One turn", prompt);
  writeNote(stack);
  const parts = partsOf(page, id);
  const { list } = parts;
  await showScale(page, at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl), 1);
  await expect(list.getByText(`echo: ${prompt}`, { exact: true })).toBeVisible();
  await openNoteBeside(page, parts);
  const first = list.locator("article[data-user]").first();
  const action = (name: string) => list.getByRole("button", { name, exact: true }).last();
  const replay = first.getByRole("button", { name: "AG-UI 재생", exact: true });
  await replay.focus();
  await expectHit(replay, "first replay");
  const text = first.getByText(prompt, { exact: true });
  await expectHit(text, "first message");
  const content = await box(first.locator("[data-row-text]"));
  const controls = await box(replay);
  expect(content.y).toBeGreaterThanOrEqual(controls.y + controls.height);
  await action("복사").focus();
  for (const label of ["복사", "참고 자료에 담기", "노트로 보내기", "AG-UI 재생"]) {
    const button = action(label);
    await expect(button).toBeFocused();
    await expectHit(button, label);
    if (label !== "AG-UI 재생") await page.keyboard.press("Tab");
  }
  expect(await list.evaluate((node) => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: "AG-UI 재생" })).toBeVisible();
});

test("a conversation keeps its parts in the smallest window and in half a pane", async ({ page, stack }) => {
  test.slow();
  useWords(stack);
  const folder = join(stack.home, "talk");
  const id = await startChat(stack, folder, "Small talk", "run: touch a.txt");
  writeNote(stack);
  const parts = partsOf(page, id);
  const { chat, list, card, answers, composer, send, request, waiting, about, note } = parts;
  const reserved = chat.getByRole("button", { name: "전송 예약 2개" });
  const more = chat.getByRole("button", { name: "더 보기", exact: true });
  const url = at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl);

  await showScale(page, url, 1);
  await reserve(page, parts, "first", "second");

  for (const scale of [1, 1.5]) {
    await test.step(`UI scale ${scale * 100}%`, async () => {
      await showScale(page, url, scale);
      await expect(card).toBeVisible();
      // At 150% the pane is so low that the request takes the place of the settings and of the reservations.
      const low = scale > 1;
      await expect(parts.settings).toBeVisible({ visible: !low });
      await expect(reserved).toBeVisible({ visible: low });
      await expect(waiting).toHaveCount(low ? 0 : 2);
      await expect(about).toHaveAttribute("aria-expanded", "false");
      await expect(more).toBeHidden();
      expect((await box(list)).height, "list").toBeGreaterThanOrEqual(64 * scale - 0.5);
      for (const [part, name] of [
        [request, "[요청 보기]"],
        [composer, "composer"],
        [send, "[전송 예약]"],
      ] as const)
        await inside(part, chat, name);
      for (const part of [list, chat.getByRole("region", { name: "예약 목록" }), composer.locator("..")])
        expect(await part.evaluate((node) => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(0);

      await composer.focus();
      await page.keyboard.press("Shift+Tab");
      await expect(request).toBeFocused();
      await page.keyboard.press("Enter");
      // The head of the card is in view already.
      await expect(answers).toBeFocused();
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
      await inside(send, chat, "[전송 예약] under the unfolded head");
      await about.press("Enter");
      await expect(more).toBeHidden();

      await openNoteBeside(page, parts);
      await inside(composer, chat, "composer in half a pane");
      await inside(send, chat, "[전송 예약] in half a pane");
      const [field, button] = [await box(composer), await box(send)];
      expect(button.y, "[전송 예약] under the composer").toBeGreaterThanOrEqual(field.y + field.height - 0.5);
      if (low) {
        // Leave the end deliberately. The way back must not cover a button as it scrolls into view.
        await list.press("Home");
        const end = toEnd(page);
        await expect(end).toBeVisible();
        await expectHit(end, "[맨 아래로]");
        const view = await box(list);
        expect((await box(end)).y, "[맨 아래로] below the messages").toBeGreaterThanOrEqual(view.y + view.height - 0.5);
        // The list is lower than the card: it scrolls to what does not fit.
        for (const [lines, draft] of Object.entries({ "one line": "한 줄", "three lines": "한 줄\n두 줄\n세 줄" })) {
          await composer.fill(draft);
          for (const name of ["이번만 허용", "거절"])
            await expectReach(card.getByRole("button", { name, exact: true }), `[${name}] over a draft of ${lines}`);
        }
        await composer.fill("");
        // Scrolling to the answers can itself resume following. Leave the end again to test the way back.
        await list.press("Home");
        await end.click();
        await expect(list).toHaveAttribute("data-following", "true");
      } else {
        const [words, ask] = [await box(chat.getByText(/^답을 기다리는 요청/)), await box(request)];
        expect(ask.y, "[요청 보기] under its words").toBeGreaterThanOrEqual(words.y + words.height - 0.5);

        // What is said of a locked button covers none, whichever way the focus goes.
        const head = parts.settings.locator("..");
        await head.getByRole("button", { name: /^문맥/, expanded: false }).press("Enter");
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
      }
      await note.getByRole("button", { name: /칸 닫기$/ }).click();
      await expect(note).toBeHidden();
    });
  }

  await composer.focus();
  await page.keyboard.press("Shift+Tab");
  await expect(request).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(answers).toBeFocused();
  await page.keyboard.press("Tab");
  const allow = card.getByRole("button", { name: "이번만 허용" });
  await expect(allow).toBeFocused();
  // After the split closes, [맨 아래로] can still take enough room to make even this prompt scroll.
  const held = card.getByText("끝까지 내려 본 뒤 허용할 수 있습니다.");
  await expect(held.or(card.getByRole("button", { name: "이번만 허용", disabled: false }))).toBeVisible();
  if (await held.isVisible()) {
    await page.keyboard.press("Shift+Tab");
    await expect(card.getByRole("group", { name: "요청 내용" })).toBeFocused();
    await page.keyboard.press("End");
    await expect(held).toBeHidden();
    await page.keyboard.press("Tab");
    await expect(allow).toBeFocused();
  }
  await pressAllow(allow, () => page.keyboard.press("Enter"));
  await expect.poll(() => existsSync(join(folder, "a.txt"))).toBe(true);
});

test("half of a window of 1280x800 leaves room for the messages", async ({ page, stack }) => {
  test.slow();
  useWords(stack);
  const id = await startChat(stack, join(stack.home, "talk"), "Half a window", "run: touch a.txt");
  writeNote(stack);
  const parts = partsOf(page, id);
  const { chat, list, card, composer, send, waiting, about } = parts;
  await page.setViewportSize({ width: 1280, height: 800 });
  await showScale(page, at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl), 1);
  // One pane alone has the short form too.
  await expect(about).toBeVisible();
  await reserve(page, parts, "먼저 할 일", `다음에 할 ${"긴 ".repeat(60)}일`);
  await openNoteBeside(page, parts);
  await expect(card).toBeVisible();

  expect((await box(chat)).height, "pane").toBeLessThan(760);
  expect((await box(list)).height, "messages").toBeGreaterThanOrEqual(200);
  expect((await box(parts.settings)).height, "settings: one line").toBeLessThan(32);
  for (const [index, row] of (await waiting.all()).entries()) {
    await expect(row.locator("[data-order]")).toHaveText(String(index + 1));
    const [line, last] = [await box(row), await box(row.getByRole("button", { name: "지우기" }))];
    expect(line.height, "reservation: one line").toBeLessThan(40);
    expect(line.x + line.width - (last.x + last.width), "its buttons at the right end").toBeLessThan(8);
  }
  await inside(composer, chat, "composer");
  await inside(send, chat, "[전송 예약]");
  // Also with a long text in it.
  await composer.click();
  for (let line = 0; line < 14; line++) {
    await page.keyboard.type(`줄 ${line}`);
    await page.keyboard.press("Enter");
  }
  await inside(composer.locator("../.."), chat, "composer with a long text");
  await inside(send, chat, "[전송 예약] with a long text");
  await expectHit(send, "[전송 예약] with a long text");
});

test("in the smallest window at 150% a command and its answers are in view together", async ({ page, stack }) => {
  test.slow();
  useWords(stack);
  const folder = join(stack.home, "talk");
  const id = await startChat(stack, folder, "Short", "run: touch a.txt");
  const long = await startChat(stack, join(stack.home, "long"), "Long", `run: echo ${"abcdefghi ".repeat(200)}`);
  const parts = partsOf(page, id);
  const { chat, list, card, composer, waiting } = parts;
  await showScale(page, at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl), 1);
  await reserve(page, parts, "first", "second");
  await showScale(page, at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl), 1.5);
  await expect(parts.settings).toBeHidden();
  await expect(chat.getByText("답을 기다리는 요청 1개")).toBeVisible();
  await inside(card.getByText("touch a.txt", { exact: true }), list, "the command");
  for (const name of ["이번만 허용", "거절"]) {
    const button = card.getByRole("button", { name, exact: true });
    await inside(button, list, `[${name}]`);
    await expectHit(button, `[${name}]`);
  }
  // Nothing of it is hidden, so nothing has to be done first.
  await expect(card.getByRole("button", { name: "이번만 허용", exact: true })).not.toHaveAttribute("aria-disabled");
  await inside(composer, chat, "composer");

  // The reservations are one line until it is pressed.
  const reserved = chat.getByRole("button", { name: "전송 예약 2개" });
  const room = (await box(list)).height;
  await expect(waiting).toHaveCount(0);
  await reserved.click();
  await expect(waiting).toHaveCount(2);
  await inside(composer, chat, "composer under the opened reservations");
  await reserved.click();
  await expect(waiting).toHaveCount(0);
  expect((await box(list)).height, "messages").toBeCloseTo(room, 0);

  // A command too long for the list scrolls inside the card.
  const { chat: longChat, list: longList, card: longCard } = partsOf(page, long);
  await showScale(page, at(`/agents?id=${long}&renderer=dom`, stack.gatewayUrl), 1.5);
  const allow = longCard.getByRole("button", { name: "이번만 허용", exact: true });
  await expect(allow).toBeVisible();
  // The request line makes the log a size container. Its scrolling prompt then
  // adds a hint, and the virtual list measures the row again before following it.
  await expect(longChat.getByText("답을 기다리는 요청 1개")).toBeVisible();
  const held = longCard.getByText("끝까지 내려 본 뒤 허용할 수 있습니다.");
  await expect(held).toBeVisible();
  await expect(longList).toHaveAttribute("data-following", "true");
  await expect
    .poll(() =>
      longList.evaluate((list) => {
        const last = list.querySelector<HTMLElement>("[data-index]:last-child")!;
        const measured = last.parentElement!.getBoundingClientRect().bottom - last.getBoundingClientRect().bottom;
        return Math.max(Math.abs(measured), list.scrollHeight - list.scrollTop - list.clientHeight);
      }),
    )
    .toBeLessThanOrEqual(1);
  await inside(longCard, longList, "the whole card");
  const command = longCard.locator("[data-asked]");
  const scrolls = await command.evaluate((node) => ({
    more: node.scrollHeight - node.clientHeight,
    height: node.clientHeight,
  }));
  expect(scrolls.more, "more of the command").toBeGreaterThan(0);
  expect(scrolls.height, "lines of it in view").toBeGreaterThan(32);
  await inside(allow, longList, "[이번만 허용] of a long command");
  // Nothing is allowed that was not in view: its end comes first.
  await expect(allow).toHaveAttribute("aria-disabled", "true");
  await longCard.locator("[data-answers]").focus();
  await page.keyboard.press("Shift+Tab");
  await expect(command).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect.poll(() => command.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);
  await expect(allow).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("End");
  await expect(held).toBeHidden();
  await expect(allow).not.toHaveAttribute("aria-disabled");
  await inside(allow, longList, "[이번만 허용] after the end of the command");
  await pressAllow(allow);
  await expect(longCard.getByText("허용함")).toBeVisible();
});

test("in a low pane the keyboard stops a growing answer", async ({ page, stack }) => {
  useWords(stack);
  const id = await startChat(stack, join(stack.home, "talk"), "Small talk", "slow: 240");
  const { chat, list, composer, about } = partsOf(page, id);
  await showScale(page, at(`/agents?id=${id}&renderer=dom`, stack.gatewayUrl), 1.5);
  // Another height does not lose the focus.
  await about.focus();
  await page.setViewportSize({ ...WINDOW, height: 1500 });
  await expect(chat.getByRole("button", { name: "제목 고치기" })).toBeFocused();
  await page.setViewportSize(WINDOW);
  await expect(about).toBeFocused();
  const stop = chat.getByRole("button", { name: "중단", exact: true });
  await composer.focus();
  await page.keyboard.press("Shift+Tab");
  await expect(list).not.toHaveText((await list.textContent())!);
  await expect(stop).toBeFocused();
  await expectHit(stop, "[중단]");
  await page.keyboard.press("Enter");
  await expect(list.getByText("답변을 중단했습니다")).toBeVisible();
});
