import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator } from "@playwright/test";
import { startChat } from "./measure";
import { expect, test } from "./support";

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

  await page.getByRole("button", { name: /^권한: / }).focus();
  await page.keyboard.press("Enter");
  const choice = page.getByRole("menu", { name: "권한" }).locator("[data-highlighted]");
  await expect(choice).toHaveCount(1);
  const picked = await colours(choice);
  expect(picked.own, "chosen permission").toEqual(picked.chosen);
  await page.keyboard.press("Escape");

  const composer = page.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
  await composer.focus();
  await page.keyboard.type("/re");
  const candidate = page.getByRole("listbox", { name: "후보" }).getByRole("option", { selected: true });
  await expect(candidate).toContainText("/re");
  for (const part of [candidate, candidate.locator(".cm-completionDetail")]) {
    const { own, chosen } = await colours(part);
    expect(own!.color, "chosen candidate").toBe(chosen!.color);
  }
  const shown = await colours(candidate);
  expect(shown.own, "chosen candidate").toEqual(shown.chosen);

  // The mark of a command is no colour alone.
  await page.keyboard.press("Enter");
  const mark = composer.locator(".cm-command");
  await expect(mark).toHaveCSS("text-decoration-line", "underline");
  const marked = await colours(mark);
  expect(marked.own, "mark of a command").toEqual(marked.chosen);
});
