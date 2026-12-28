/** The journeys `settings` of `chat.spec.ts`: the model, the reasoning and the permission of a conversation. */
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { queue, reserve, waitingWith } from "./chatQueue";
import { answered, begin, composer, log, openChat, popOut, send } from "./chatScreen";
import { type ChatTool, instructions } from "./chatTools";
import { startAfterSwitch } from "./chatVisits";
import { expect, type Stack, test } from "./support";

const { step } = test;
type Setting = "모델" | "추론" | "권한";
const AS_SET = "도구 설정대로";

const head = (page: Page) => page.getByRole("group", { name: "대화 설정" });
const setting = (page: Page, key: Setting) => head(page).getByRole("button", { name: new RegExp(`^${key}: `) });
/** The whole text of its button. */
const says = (page: Page, key: Setting, text: string) => expect(setting(page, key)).toHaveText(`${key}: ${text}`);
/** By its name. What it is marked with stands behind it. */
async function choose(page: Page, key: Setting, name: string) {
  await setting(page, key).click();
  await page.getByRole("menuitemradio", { name: new RegExp(`^${name}( |$)`) }).click();
}

export async function settingsJourney(page: Page, stack: Stack, tool: ChatTool) {
  const { first, second, narrow, wide, button = "권한 넓히기" } = tool.settings;
  const folder = await step("start after changing tools", () => startAfterSwitch(page, stack, tool));
  const received = () => tool.received(stack, folder);
  const ask = async (text: string) => {
    await send(page, text);
    await answered(page, text);
  };
  await step("open", async () => {
    expect(received().filter((line) => line.what === "setting")).toEqual([]);
    expect(instructions(received())).toEqual(["hello"]);
    await says(page, "모델", first);
    if (narrow) await says(page, "권한", narrow);
  });

  await step("another model while an answer runs", async () => {
    await send(page, "slow: 20");
    await log(page).getByText(/^느림/).waitFor();
    await setting(page, "모델").focus();
    await page.keyboard.press("Enter");
    const items = page.getByRole("menuitemradio");
    await expect(items.first()).toBeFocused();
    for (const at of [1, 2]) {
      await page.keyboard.press("ArrowDown");
      await expect(items.nth(at)).toBeFocused();
    }
    await page.keyboard.press("Enter");
    await says(page, "모델", `지금 ${first} · 다음 지시부터 ${second}`);
    const stop = page.getByRole("button", { name: "중단", exact: true });
    await stop.click();
    await expect(log(page).locator("[data-row]").last()).toHaveText("답변을 중단했습니다");
    await expect(stop).toHaveCount(0);
    await ask("hello 2");
    await says(page, "모델", second);
    const before = received().length;
    await choose(page, "모델", AS_SET);
    await ask("hello 3");
    await says(page, "모델", tool.settings.keepsCurrentModel ? second : first);
    if (tool.settings.keepsCurrentModel)
      expect(received().slice(before)).not.toContainEqual({ what: "setting", key: "model" });
  });

  if (narrow === undefined && wide === undefined) {
    await step("permission changes omitted because the tool has only one permission", async () => {
      await expect(setting(page, "권한")).toBeVisible();
    });
  } else {
    if (!narrow || !wide) throw new Error("A permission change needs both choices");
    const question = page.getByRole("dialog", { name: /^권한을 (넓힐|바꿀)까요\?$/ });
    const widens = async () => {
      await choose(page, "권한", wide);
      await expect(question.getByRole("button", { name: "취소", exact: true })).toBeFocused();
    };
    await step("a wider permission, not confirmed", async () => {
      const before = received().length;
      await widens();
      await page.keyboard.press("Enter");
      await expect(question).toHaveCount(0);
      await says(page, "권한", narrow);
      await expect(setting(page, "권한")).toBeFocused();
      // A setting may wait for the next instruction.
      await ask("hello 4");
      expect(received().slice(before)).toEqual([{ what: "instruct", text: "hello 4", command: false }]);
      await says(page, "권한", narrow);
    });
    await step("a small window changes something meanwhile", async () => {
      const popup = await popOut(page);
      await popup.setViewportSize({ width: 320, height: 480 });
      await expect(setting(popup, "권한")).toBeVisible();
      for (const part of [head(popup), popup.locator("html")])
        expect(await part.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
      await widens();
      await choose(popup, "모델", first);
      await question.getByRole("button", { name: button, exact: true }).click();
      await expect(page.getByRole("alert")).toContainText("그 사이 설정이 바뀌었습니다");
      await says(page, "권한", narrow);
      await popup.close();
    });
    await step("a wider permission", async () => {
      const before = received().length;
      await widens();
      await question.getByRole("button", { name: button, exact: true }).click();
      await expect(question).toHaveCount(0);
      await ask("hello 5");
      expect(received().slice(before)).toContainEqual({ what: "setting", key: "permission" });
      await says(page, "권한", wide);
      await page.reload();
      await says(page, "권한", wide);
      await says(page, "모델", first);
    });
  }
}

export async function refusedJourney(page: Page, stack: Stack, tool: ChatTool) {
  const { first, second, refused, refusedBy, refusedEffort } = tool.settings;
  const folder = join(stack.home, "one");
  tool.prepare(stack);
  const received = () => tool.received(stack, folder);
  await openChat(page, stack, await begin(stack, tool, folder, "one", "hello"));
  await answered(page, "hello");

  /** The tool refuses a value as it is chosen: what is sent next waits until that is taken back. */
  const isRefused = async (key: Setting, value: string, text: string) => {
    const now = await setting(page, key).textContent();
    await choose(page, key, value);
    await expect(page.getByText(new RegExp(`^${key}을 .+ 바꾸지 못했습니다`))).toBeVisible();
    await expect(setting(page, key)).toHaveText(now!);
    const before = instructions(received());
    await reserve(page, text);
    // Said once the daemon has decided about it: from then on it stays where it is.
    await expect(queue(page)).toContainText("바꾼 설정이 적용되지 않아 보낼 지시를 멈췄습니다");
    await expect(waitingWith(page, text)).toBeVisible();
    expect(instructions(received())).toEqual(before);
    await page.getByRole("button", { name: "변경 취소", exact: true }).click();
    await answered(page, text);
    await expect(queue(page)).toHaveCount(0);
  };
  await step("a model that is refused", async () => {
    if (refusedBy === "setting") return isRefused("모델", refused, "거절될 지시");
    await choose(page, "모델", refused);
    await send(page, "거절될 지시");
    await expect(waitingWith(page, "거절될 지시")).toContainText("도구가 거절했습니다");
    await says(page, "모델", `지금 ${first} · 다음 지시부터 ${refused}`);
    await choose(page, "모델", second);
    await waitingWith(page, "거절될 지시").getByRole("button", { name: "전송 예약", exact: true }).click();
    await queue(page).getByRole("button", { name: "계속", exact: true }).click();
    await answered(page, "거절될 지시");
    await says(page, "모델", second);
    await expect(queue(page)).toHaveCount(0);
  });
  if (refusedEffort) await step("a reasoning that is refused", () => isRefused("추론", refusedEffort, "추론 뒤"));

  await step("compact the context", async () => {
    const meter = page.getByRole("meter", { name: "문맥" });
    await expect(meter).toBeVisible();
    await page.getByRole("button", { name: "문맥 압축", exact: true }).click();
    const sure = page.getByRole("dialog", { name: "문맥을 압축할까요?" });
    await expect(sure.getByRole("button", { name: "취소", exact: true })).toBeFocused();
    await sure.getByRole("button", { name: "문맥 압축", exact: true }).click();
    await expect(log(page).getByText("문맥을 압축했습니다", { exact: true })).toHaveCount(1);
    // Codex goes on telling how much there is. This tool knows it only after the next answer.
    if (tool.name === "synthetic") await expect(meter).toHaveCount(0);
    await send(page, "hello 6");
    await answered(page, "hello 6");
    await expect(meter).toHaveText("문맥 12만 / 25.8만");
    await expect(log(page).getByText("문맥을 압축했습니다", { exact: true })).toHaveCount(1);
    await log(page).focus();
    await page.keyboard.press("Home");
    await expect(log(page).locator("[data-row]").first().getByText("hello", { exact: true })).toBeVisible();
    await expect(composer(page)).toBeVisible();
  });
}
