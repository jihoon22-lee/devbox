import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator } from "@playwright/test";
import { answered, begin, chatUrl, log, writeSaid } from "./chatScreen";
import { CHAT_TOOLS } from "./chatTools";
import { startChat } from "./measure";
import { expect, test } from "./support";
import { expectReadable, look, showTheme, THEMES } from "./themes";

/** Every colour an answer can have. `emphasis` and `strong` have none of their own, `invalid` that of `tag`. */
const COLOURS = "comment keyword string number function type property tag heading link inserted deleted".split(" ");
const ANSWER = `# 제목

본문 글과 \`한 낱말\`, [문서](https://example.com/a), src/main.rs:3

> 인용한 글

\`\`\`ts
// 설명
export class First { size = 3; }
const name: string = call("글");
\`\`\`

\`\`\`html
<p class="a">글</p>
\`\`\`

\`\`\`md
# 큰 글
[글](https://example.com)
\`\`\`

\`\`\`diff
+새 줄
-옛 줄
\`\`\`

\`\`\`
색 없는 줄
\`\`\`
`;

test("every colour of an answer can be read", async ({ page, stack }) => {
  const tool = CHAT_TOOLS.find(({ name }) => name === "synthetic")!;
  const folder = join(stack.home, "one");
  tool.prepare(stack);
  writeSaid(folder, "colours.json", { head: ANSWER });
  const id = await begin(stack, tool, folder, "one", "say: colours.json");
  const list = log(page);
  for (const theme of THEMES.slice(0, 2))
    await test.step(theme.name, async () => {
      await showTheme(page, chatUrl(stack, id), theme);
      await answered(page, "say: colours.json");
      // The parsers of the languages come later than the text.
      for (const name of COLOURS) await list.locator(`.tok-${name}`).first().waitFor();
      const parts = {
        text: list.getByText(/^본문 글과/),
        heading: list.getByRole("heading", { name: "제목" }),
        quote: list.getByText("인용한 글", { exact: true }),
        "a word of code": list.getByText("한 낱말", { exact: true }),
        link: list.getByRole("link").first(),
        "the host of a link": list.getByRole("link").first().getByText("(example.com)"),
        path: list.getByRole("button", { name: "src/main.rs:3", exact: true }),
        "the name of a language": list.getByText("diff", { exact: true }),
        "code without colour": list.getByText("색 없는 줄", { exact: true }),
      };
      for (const [name, part] of Object.entries(parts)) expectReadable(await look(part), `${theme.name}: ${name}`);
      for (const part of await list.locator("[class*=tok-]").all())
        expectReadable(await look(part), `${theme.name}: ${await part.getAttribute("class")}`);
    });
});

/** The colours of `node`, beside the ones the user's high contrast theme has for what is chosen. */
const colours = (node: Locator) =>
  node.evaluate((element) => {
    const probe = document.createElement("span");
    probe.style.cssText = "forced-color-adjust: none; background: Highlight; color: HighlightText";
    document.body.append(probe);
    const [own, chosen] = [element, probe].map((each) => {
      // Without the last one the text stands on a plate that covers its background.
      const { backgroundColor, color, forcedColorAdjust } = getComputedStyle(each);
      return { backgroundColor, color, forcedColorAdjust };
    });
    probe.remove();
    return { own, chosen };
  });

test("high contrast shows what is chosen in the lists of a conversation", async ({ page, stack }) => {
  const commands = [
    { name: "review", description: "look at it" },
    { name: "report", description: "write it down" },
  ];
  writeFileSync(stack.chatScript, JSON.stringify([{ on: "words", commands }]));
  const id = await startChat(stack, join(stack.home, "talk"), "Small talk", "hello");
  await page.emulateMedia({ forcedColors: "active" });
  await page.goto(`/agents?id=${id}&renderer=dom&gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await expect(page.getByRole("log", { name: "대화" }).getByText("echo: hello")).toBeVisible();

  const permission = page.getByRole("button", { name: /^권한: / });
  await permission.focus();
  await page.keyboard.press("Enter");
  const choice = page.getByRole("menu", { name: "권한" }).locator("[data-highlighted]");
  await expect(choice).toHaveCount(1);
  const picked = await colours(choice);
  expect(picked.own, "chosen permission").toEqual(picked.chosen);
  await page.keyboard.press("Escape");
  // The menu returns focus to its trigger after it disappears.
  await expect(permission).toBeFocused();

  const composer = page.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
  await composer.focus();
  await expect(composer).toBeFocused();
  await page.keyboard.type("/re");
  const candidate = page.getByRole("listbox", { name: "후보" }).getByRole("option", { selected: true });
  await expect(candidate).toContainText("/re");
  for (const part of [candidate, candidate.locator(".cm-completionDetail")]) {
    const { own, chosen } = await colours(part);
    expect(own!.color, "chosen candidate").toBe(chosen!.color);
  }
  const shown = await colours(candidate);
  expect(shown.own, "chosen candidate").toEqual(shown.chosen);

  // The list takes no key right after it opened.
  const seen = await page.evaluate(() => performance.now());
  await page.waitForFunction((seen) => performance.now() - seen > 100, seen);
  // The mark of a command is no colour alone.
  await page.keyboard.press("Enter");
  const mark = composer.locator(".cm-command");
  await expect(mark).toHaveCSS("text-decoration-line", "underline");
  const marked = await colours(mark);
  expect(marked.own, "mark of a command").toEqual(marked.chosen);
});
