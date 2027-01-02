import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { editWhileSent, queue, reserve, watchFor } from "./chatQueue";
import {
  answered,
  begin,
  chatUrl,
  composer,
  incomingChat,
  log,
  openChat,
  popOut,
  pressAllow,
  send,
  taskRow,
  toEnd,
  wheelOut,
  wheelTo,
  writeSaid,
} from "./chatScreen";
import { CHAT_TOOLS, instructions, type Received } from "./chatTools";
import { changedLine, pasteImage, pastJourney } from "./chatVisits";
import { placeOf, watchEnd, watchText } from "./frames";
import { Ime } from "./ime";
import { refusedJourney, settingsJourney } from "./settingsJourney";
import { composerText, copied, expect, showScale, test } from "./support";
import { losing, pressEnter, pressTooSoon } from "./twoWindows";

// Each is one long way through the screen, with a stack of its own.
test.describe.configure({ mode: "parallel" });
const { step } = test;
/** What nobody sees: the browser puts text on whole pixels. */
const PIXEL = 1;
const expectStill = (seen: { by: number; gone: number }) => {
  expect(seen.gone, "frames without it").toBe(0);
  expect(seen.by).toBeLessThanOrEqual(PIXEL);
};

test("long: a reader keeps the place in a long conversation", async ({ page, context, stack }) => {
  // The same 400 rows must survive reloads, a daemon restart and a second window before the zoom check.
  test.slow();
  const tool = CHAT_TOOLS.find(({ name }) => name === "synthetic")!;
  const folder = join(stack.home, "one");
  // Of the headless browser: the clipboard of the user is another one.
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  tool.prepare(stack);
  const tail = Array.from({ length: 100 }, (_, index) => `- 줄 ${index + 1}\n`);
  for (const name of ["a", "b", "c", "d"]) writeSaid(folder, `${name}.json`, { head: "", tail, every: 5 });
  const block = (number: number, lines: number) =>
    `### 블록 ${number}\n\n\`\`\`ts\n${Array.from({ length: lines }, (_, line) => `const n${line + 1} = ${number};`).join("\n")}\n\`\`\`\n\n`;
  const table = `| 이름 | 값 |\n| --- | --- |\n${Array.from({ length: 12 }, (_, row) => `| 칸 ${row + 1} | ${row} |\n`).join("")}\n`;
  // The last block is long enough to be cut.
  const blocks = Array.from(
    { length: 20 },
    (_, index) => block(index + 1, index === 19 ? 45 : 8) + (index === 9 ? table : ""),
  );
  writeSaid(folder, "blocks.json", { head: blocks.join("") });
  const id = await begin(stack, tool, folder, "one", "say: blocks.json");
  const list = log(page);
  const tab = (name: string) => page.getByRole("tab", { name, exact: true });

  // High enough for a command and what came after it.
  await page.setViewportSize({ width: 1280, height: 1200 });
  await step("open", async () => {
    await openChat(page, stack, id);
    await answered(page, "say: blocks.json");
  });

  await step("copy a row, and a text that is cut on the screen", async () => {
    const said = "echo: say: blocks.json";
    const last = list.getByRole("article").last();
    await last.hover();
    await last.getByRole("button", { name: "복사", exact: true }).click();
    await expect(last.getByRole("button", { name: "복사했습니다", exact: true })).toBeVisible();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(said);
    const code = (await list.locator("pre").last().boundingBox())!;
    const end = (await last.getByText(said, { exact: true }).boundingBox())!;
    await page.mouse.move(code.x + 1, code.y + code.height - 10);
    await page.mouse.down();
    await page.mouse.move(end.x + end.width - 1, end.y + end.height / 2, { steps: 3 });
    await page.mouse.up();
    const text = await copied(page);
    expect(text).toContain("처음 30줄만 보입니다 · 나머지 15줄");
    expect(text.endsWith(said)).toBe(true);
  });

  await step("400 rows, the end in view", async () => {
    await send(page, "many: 400");
    await answered(page, "many: 400");
    await expect(list.getByText("echo: many: 400", { exact: true })).toBeInViewport({ ratio: 1 });
    await expect(list).toHaveAttribute("data-following", "true");
    expect(await list.getByRole("article").count()).toBeLessThanOrEqual(40);
  });

  await step("the wheel leaves the end", async () => {
    await wheelTo(page, "행 120", "up");
    await expect(list).toHaveAttribute("data-following", "false");
    await expect(toEnd(page)).toHaveText("맨 아래로");
  });
  const popup = await step("a window of its own", () => popOut(page));
  /** Another window asks something while a row is read here. */
  const stays = async (text: string, name: string) => {
    await placeOf(page, text);
    const moved = await watchText(page, text);
    await send(popup, `say: ${name}`);
    await answered(popup, `say: ${name}`);
    await expect(toEnd(page)).toHaveText("새 답변 보기");
    expectStill(await moved());
  };
  await step("an answer comes", () => stays("행 120", "a.json"));

  /** Where a text stands now. Gives the check that it stands there again. */
  const keeps = async (text: string) => {
    const place = await placeOf(page, text);
    return async () => expect(Math.abs((await placeOf(page, text)) - place)).toBeLessThanOrEqual(PIXEL);
  };
  const same = await keeps("행 120");
  await step("another tab and back", async () => {
    await tab("파일").click();
    await expect(list).toBeHidden();
    await tab("대화").click();
    await same();
  });
  await step("read the page anew", async () => {
    await page.reload();
    await same();
  });
  await step("another daemon", async () => {
    const moved = await watchText(page, "행 120");
    await stack.stopDaemon();
    await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
    await stack.startDaemon();
    await expect(page.getByText("데몬 연결됨")).toBeVisible();
    await same();
    // The rows are read anew, and may be gone meanwhile. They never stand elsewhere.
    const seen = await moved();
    expect(seen.by).toBeLessThanOrEqual(PIXEL);
  });

  await step("copy rows that are out of view", async () => {
    await wheelTo(page, "행 200", "down");
    const from = (await list.getByText("행 200", { exact: true }).boundingBox())!;
    const view = (await list.boundingBox())!;
    // Behind its last letter.
    await page.mouse.move(from.x + from.width - 1, from.y + from.height / 2);
    await page.mouse.down();
    // In any page Chromium forgets where a press was that turns the wheel before it moves.
    await page.mouse.move(from.x + 1, from.y + from.height / 2, { steps: 2 });
    // So far that some of the rows between are not drawn.
    await wheelOut(page, "행 200", "up");
    const rows = list.getByText(/^행 \d+$/);
    let to = 0;
    for (const row of await rows.all()) {
      const box = (await row.boundingBox())!;
      if (box.y < view.y) continue;
      to = Number((await row.textContent())!.slice(2));
      await page.mouse.move(box.x + 1, box.y + box.height / 2, { steps: 3 });
      break;
    }
    await page.mouse.up();
    const text = await copied(page);
    const all = Array.from({ length: (200 - to) / 2 + 1 }, (_, index) => `행 ${to + index * 2}`);
    expect(text.split("\n").filter((line) => /^행 \d+$/.test(line))).toEqual(all);
    expect(text).not.toContain("복사");
    const drawn = await rows.allTextContents();
    expect(all.some((each) => !drawn.includes(each))).toBe(true);
    await list.focus();
    await page.keyboard.press("Control+A");
    expect(await copied(page)).toBe(`행 ${to}`);
  });

  await step("to the first row", async () => {
    await list.focus();
    await page.keyboard.press("Home");
    await wheelTo(page, "블록 10", "down");
  });
  await step("read the page anew between high rows", async () => {
    const same = await keeps("블록 10");
    await page.reload();
    await same();
  });

  /** Everything that comes now is seen at the end. */
  const follows = async (name: string) => {
    await toEnd(page).click();
    await expect(list).toHaveAttribute("data-following", "true");
    await expect(toEnd(page)).toHaveCount(0);
    const off = await watchEnd(page);
    await send(page, `say: ${name}`);
    await answered(page, `say: ${name}`);
    expect(await off()).toBeLessThanOrEqual(PIXEL);
    await expect(list).toHaveAttribute("data-following", "true");
  };
  await step("the end again", async () => {
    await expect(toEnd(page)).toHaveText("새 답변 보기");
    await follows("b.json");
  });

  const command = list.getByRole("button", { name: /^\$ seq 30/ });
  const unfolds = async (meanwhile = async () => {}) => {
    await expect(list).toHaveAttribute("data-following", "true");
    await expect(command).toBeInViewport();
    const moved = await watchText(page, "seq 30");
    await command.click();
    await expect(command).toHaveAttribute("aria-expanded", "true");
    await expect(list).toHaveAttribute("data-following", "false");
    await meanwhile();
    expectStill(await moved());
  };
  await step("unfold a command at the end", async () => {
    await send(page, "run: seq 30");
    await pressAllow(list.getByRole("button", { name: "이번만 허용", exact: true }));
    await answered(page, "run: seq 30");
    for (const short of ["하나", "둘", "셋"]) {
      await send(page, short);
      await answered(page, short);
    }
    await unfolds();
  });
  await step("unfold it while an answer comes", async () => {
    await command.click();
    await list.press("End");
    await send(page, "slow: 2");
    await list.getByText(/^느림/).waitFor();
    // The end of it is out of view here.
    await unfolds(() => answered(popup, "slow: 2"));
    await expect(list).toHaveAttribute("data-following", "false");
  });

  await step("at 125 %", async () => {
    await showScale(page, chatUrl(stack, id), 1.25);
    await wheelTo(page, "행 380", "up");
    await stays("행 380", "c.json");
    await follows("d.json");
  });
});

/** How many answers to its requests a tool was given. */
const answers = (received: Received[]) => received.filter(({ what }) => what === "answer").length;

for (const tool of CHAT_TOOLS) {
  test(`delivery: nothing is said twice or to another, with ${tool.name}`, async ({ page, stack }) => {
    const [folder, other] = [join(stack.home, "one"), join(stack.home, "two")];
    const connection = await losing(page);
    tool.prepare(stack);
    // Blanks enough to push the second command out of a box that does not break its lines.
    const first = `run: touch a.txt${" ".repeat(300)}; true`;
    const second = "run: touch b.txt; for i in $(seq 100); do [ -e go ] && break; sleep 0.1; done";
    const id = await begin(stack, tool, folder, "one", first);
    const cards = (window: Page) => log(window).locator("[data-request]");
    const allow = (window: Page) => log(window).getByRole("button", { name: tool.card.allow, exact: true });
    const received = () => tool.received(stack, folder);

    const popup = await step("the same card in two windows", async () => {
      await openChat(page, stack, id);
      await allow(page).waitFor();
      const popup = await popOut(page);
      await allow(popup).waitFor();
      for (const window of [page, popup])
        expect(await cards(window).evaluate((card) => card.scrollWidth - card.clientWidth)).toBe(0);
      return popup;
    });

    await step("a press meant for the card before", async () => {
      await send(page, second);
      for (const window of [page, popup]) await expect(queue(window)).toContainText("touch b.txt");
      const pressed = await pressTooSoon(allow(popup));
      await tool.refuse(page);
      const buttons = await pressed();
      expect(buttons).toContain(tool.card.allow);
      await expect(allow(popup)).toBeVisible();
      expect(answers(received())).toBe(1);
      expect(existsSync(join(folder, "b.txt"))).toBe(false);
    });

    await step("the same press in time", async () => {
      await allow(popup).focus();
      await pressAllow(allow(popup), async () => {
        await expect(allow(popup)).toBeFocused();
        await pressEnter(popup);
      });
      await expect(cards(page).last()).toContainText(tool.card.allowed);
      await expect.poll(() => existsSync(join(folder, "b.txt"))).toBe(true);
      expect(answers(received())).toBe(2);
      expect(existsSync(join(folder, "a.txt"))).toBe(false);
    });

    const bell = page.getByRole("button", { name: /^알림 \d+개$/ });
    const notice = (state: string) => page.getByRole("button", { name: new RegExp(`one · ${state}`) });
    await step("the notice of a request that is over", async () => {
      await bell.click();
      await notice("입력 대기").click();
      await expect(page.getByText("알림의 요청은 이미 끝났습니다", { exact: true })).toBeVisible();
      writeFileSync(join(folder, "go"), "");
      await answered(page, second);
    });
    await step("the notice of a question, answered with keys", async () => {
      await bell.click();
      await notice("다음 지시 대기").waitFor();
      await page.keyboard.press("Escape");
      await send(page, "ask");
      await log(page).getByRole("button", { name: "답 보내기", exact: true }).waitFor();
      await bell.click();
      await notice("입력 대기").click();
      await expect(
        log(page)
          .getByRole("article")
          .filter({ has: page.getByRole("group", { name: tool.card.question }) }),
      ).toBeFocused();
      await page.keyboard.press("Tab");
      await page.keyboard.press("Space");
      await expect(log(page).getByRole("radio", { name: "빨강", exact: true })).toBeChecked();
      const done = log(page).getByRole("button", { name: "답 보내기", exact: true });
      for (let press = 0; press < 5 && !(await done.evaluate((el) => el === document.activeElement)); press++)
        await page.keyboard.press("Tab");
      await expect(done).toBeFocused();
      await expect(done).not.toHaveAttribute("aria-disabled", "true");
      await page.keyboard.press("Enter");
      await answered(page, "ask");
      expect(answers(received())).toBe(3);
    });

    const asked = [first, second, "ask"];
    await step("another task in the middle of a syllable", async () => {
      const two = await incomingChat(page, "one", "two", (title) => begin(stack, tool, other, title, "hello"));
      const ime = new Ime(page, await page.context().newCDPSession(page));
      await composer(page).focus();
      await ime.type("한글 지시 ");
      await ime.type("끝", { finish: false });
      await ime.enter("passes", { ctrl: true });
      await two.select();
      await answered(page, "hello");
      expect(await composerText(page)).toBe("");
      await taskRow(page, "one").click();
      await expect(taskRow(page, "one")).toHaveAttribute("aria-current", "true");
      await log(page).getByText("echo: ask", { exact: true }).waitFor();
      const whole = "한글 지시 끝";
      const outcome = async () => {
        const sent = instructions(received()).slice(asked.length);
        const kept = await composerText(page);
        if (sent.length === 1 && sent[0] === whole && !kept) return "sent";
        return !sent.length && kept === whole ? "kept" : JSON.stringify([sent, kept]);
      };
      await expect.poll(outcome).toMatch(/^(sent|kept)$/);
      if ((await outcome()) === "sent") asked.push(whole);
      else await composer(page).fill("");
    });

    await step("an answer that is lost", async () => {
      await log(page).press("End");
      await expect(log(page)).toHaveAttribute("data-following", "true");
      connection.lose("agents.submit");
      await send(page, "한 번만");
      await answered(page, "한 번만");
      expect(connection.lost()).toBe(1);
      await expect.poll(() => composerText(page)).toBe("");
      expect(instructions(received())).toEqual([...asked, "한 번만"]);
      await send(page, "한 번만");
      await expect(log(page).getByText("echo: 한 번만", { exact: true })).toHaveCount(2);
      expect(instructions(received())).toEqual([...asked, "한 번만", "한 번만"]);
      expect(instructions(tool.received(stack, other))).toEqual(["hello"]);
      expect(answers(received())).toBe(3);
    });
  });

  test(`delivery: an edited queue survives a stop and reload, with ${tool.name}`, async ({ page, stack }) => {
    const folder = join(stack.home, "one");
    tool.prepare(stack);
    const received = () => tool.received(stack, folder);
    const asked = ["hello"];
    await openChat(page, stack, await begin(stack, tool, folder, "one", "hello"));
    await answered(page, "hello");
    const popup = await popOut(page);
    await answered(popup, "hello");

    await step("an instruction that goes while it is edited", async () => {
      const removed = await watchFor(popup, "지웠습니다");
      await editWhileSent(page, popup, tool);
      expect(await composerText(popup)).toBe("첫 예약 고침");
      await answered(page, "둘째 고침");
      asked.push("run: true", "첫 예약", "둘째 고침");
      expect(instructions(received())).toEqual(asked);
      expect(await removed()).toBe(false);
    });

    await step("a stop holds what waits", async () => {
      await send(page, "slow: 30");
      await log(page).getByText(/^느림/).waitFor();
      await reserve(page, "셋째");
      await page.keyboard.press("Control+Shift+X");
      await expect(queue(page)).toContainText("중단해서 보낼 지시를 멈췄습니다");
      const stopped = Date.now();
      const last = log(page).locator("[data-row]").last();
      await expect(last).toHaveText("답변을 중단했습니다");
      await page.reload();
      await expect(last).toHaveText("답변을 중단했습니다");
      asked.push("slow: 30");
      // Time enough for what is wrongly sent.
      await expect.poll(() => Date.now() - stopped).toBeGreaterThan(2000);
      expect(instructions(received())).toEqual(asked);
      await queue(popup).getByRole("button", { name: "계속", exact: true }).click();
      await answered(page, "셋째");
      expect(instructions(received())).toEqual([...asked, "셋째"]);
      for (const window of [page, popup]) await expect(queue(window)).toHaveCount(0);
    });

    await step("send the lines as quoted after the file changed", () => changedLine(page, folder, received));
  });

  test(`keys: what Enter does while a word is written, with ${tool.name}`, async ({ page, stack }) => {
    const folder = join(stack.home, "one");
    tool.prepare(stack);
    for (const [name, file] of [
      ["docs", "내 메모.md"],
      ["src", "main.rs"],
    ] as const) {
      mkdirSync(join(folder, name), { recursive: true });
      writeFileSync(join(folder, name, file), "");
    }
    const id = await begin(stack, tool, folder, "one", "hello");
    const box = composer(page);
    const received = () => tool.received(stack, folder);
    /** Only what the user asked for. */
    const asked: string[] = ["hello"];
    const options = page.getByRole("listbox", { name: "후보" }).getByRole("option");
    const commandLine = page.getByText(/^명령으로 보냅니다: /);
    await step("open", async () => {
      await openChat(page, stack, id);
      await answered(page, "hello");
      await box.focus();
    });
    const ime = new Ime(page, await page.context().newCDPSession(page));
    const compose = (text: string) => ime.type(text, { finish: false });
    const arrives = async (text: string) => {
      asked.push(text);
      await expect.poll(() => instructions(received())).toEqual(asked);
      await expect.poll(() => composerText(page)).toBe("");
    };

    await step("Enter breaks the line", async () => {
      await compose("한");
      await ime.enter("swallowed");
      expect(await composerText(page)).toBe("한");
      await compose("한");
      await ime.enter("passes");
      expect(await composerText(page)).toBe("한한\n");
      await compose("글");
      await ime.enter("passes", { ctrl: true });
      await arrives("한한\n글");
    });

    await step("Enter sends", async () => {
      await page.getByRole("button", { name: "설정", exact: true }).click();
      await page.getByRole("checkbox", { name: "Enter로 보내기", exact: true }).check();
      await page.getByRole("tab", { name: /^one/ }).click();
      await box.focus();
      for (const [order, text] of [
        ["swallowed", "둘"],
        ["passes", "둘둘"],
      ] as const) {
        await compose("둘");
        await ime.enter(order);
        expect(await composerText(page)).toBe(text);
      }
      await page.keyboard.press("Enter");
      await arrives("둘둘");
    });

    /** The list takes no key right after it opened, nor right after a late answer. */
    const stands = async (...rows: RegExp[]) => {
      await expect(options).toHaveText(rows);
      await expect(page.locator(".cm-tooltip-autocomplete-disabled")).toHaveCount(0);
      const seen = await page.evaluate(() => performance.now());
      await page.waitForFunction((seen) => performance.now() - seen > 100, seen);
    };
    const [first, second] = tool.commands.map((command) => command.name) as [string, string];
    const listStands = (...names: string[]) => stands(...names.map((name) => new RegExp(`^/${name}`)));
    const chosen = () => box.getAttribute("aria-activedescendant");

    await step("a command is picked", async () => {
      await page.keyboard.type("/");
      await listStands(first, second);
      expect(await chosen()).toBe(await options.first().getAttribute("id"));
      await compose("이");
      await ime.enter("passes");
      expect(await composerText(page)).toBe("/이");
      await listStands(second);
      expect(await composerText(page)).toBe("/이");
      await page.keyboard.press("Enter");
      expect(await composerText(page)).toBe(`/${second} `);
      await expect(commandLine).toContainText(`명령으로 보냅니다: /${second}`);
      await page.keyboard.type("a");
      await page.keyboard.press("Enter");
      await arrives(`/${second} a`);
      expect(received().at(-1)).toEqual({ what: "instruct", text: `/${second} a`, command: true });
    });

    await step("arrows and the mouse during a syllable", async () => {
      await page.keyboard.type("/");
      await listStands(first, second);
      await compose("바");
      await ime.arrow("ArrowDown");
      expect(await composerText(page)).toBe("/바");
      await listStands(first, second);
      await page.keyboard.press("ArrowUp");
      expect(await composerText(page)).toBe("/바");
      await expect(options).toHaveCount(2);
      await page.keyboard.press("Backspace");
      await compose("이");
      await listStands(second);
      await options.click();
      expect(await composerText(page)).toBe("/이");
      await ime.commit();
      await listStands(second);
      await options.click();
      expect(await composerText(page)).toBe(`/${second} `);
      await expect(box).toBeFocused();
      await page.keyboard.type("b");
      await page.keyboard.press("Enter");
      await arrives(`/${second} b`);
      expect(received().at(-1)).toEqual({ what: "instruct", text: `/${second} b`, command: true });
    });

    await step("a pasted line that looks like a command", async () => {
      const line = `/${first} 12% 사용`;
      await box.evaluate((el, line) => {
        const clipboardData = new DataTransfer();
        clipboardData.setData("text/plain", line);
        el.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
      }, line);
      expect(await composerText(page)).toBe(line);
      await expect(options).toHaveCount(0);
      await expect(commandLine).toHaveCount(0);
      await page.keyboard.press("Enter");
      if (tool.slashText) {
        await expect(
          page.getByText("/로 시작하는 글은 도구가 명령으로 실행할 수 있어 보내지 않았습니다", { exact: false }),
        ).toBeVisible();
        expect(await composerText(page)).toBe(line);
        await box.fill("");
        await page.keyboard.type("end");
        await page.keyboard.press("Enter");
        await arrives("end");
      } else {
        await arrives(line);
        expect(received().at(-1)).toEqual({ what: "instruct", text: line, command: false });
      }
    });

    await step("a file is picked", async () => {
      await ime.type("읽어 줘 @");
      await compose("메");
      await stands(/^내 메모\.md/);
      await ime.commit();
      await stands(/^내 메모\.md/);
      await page.keyboard.press("Tab");
      expect(await composerText(page)).toBe('읽어 줘 @"docs/내 메모.md" ');
      await page.keyboard.press("Control+Z");
      expect(await composerText(page)).toBe("읽어 줘 @메");
    });
    await step("Escape leaves the text to be sent", async () => {
      await box.fill("");
      await page.keyboard.type("@main");
      await stands(/^main\.rs/);
      await page.keyboard.press("Escape");
      await expect(options).toHaveCount(0);
      expect(await composerText(page)).toBe("@main");
      await page.keyboard.press("Enter");
      await arrives("@main");
    });

    if (tool.images) await step("paste a picture, send and reload", () => pasteImage(page));
    if (tool.name !== "synthetic") return;
    await step("the list at 125 %", async () => {
      await showScale(page, chatUrl(stack, id), 1.25);
      await composer(page).focus();
      await page.keyboard.type("/");
      await listStands(first, second);
      const list = (await page.locator(".cm-tooltip-autocomplete").boundingBox())!;
      const letter = await box.evaluate((el) => {
        const range = document.createRange();
        range.selectNodeContents(document.createTreeWalker(el, NodeFilter.SHOW_TEXT).nextNode()!);
        const { left, top } = range.getBoundingClientRect();
        return { left, top };
      });
      expect(Math.abs(list.x - letter.left)).toBeLessThanOrEqual(8);
      expect(list.y + list.height).toBeLessThanOrEqual(letter.top + PIXEL);
    });
  });

  test(`settings: what is chosen and what the tool says, with ${tool.name}`, ({ page, stack }) =>
    settingsJourney(page, stack, tool));

  test(`settings: a refused change and context compaction, with ${tool.name}`, ({ page, stack }) =>
    refusedJourney(page, stack, tool));

  test(`past: two windows carry on one conversation, with ${tool.name}`, ({ page, stack }) =>
    pastJourney(page, stack, tool));
}
