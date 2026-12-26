/** The instructions of a conversation that wait for their turn, as they are on the screen. */
import type { Page } from "@playwright/test";
import { composer, log, pressAllow, send } from "./chatScreen";
import type { ChatTool } from "./chatTools";
import { Ime } from "./ime";
import { expect } from "./support";

export const queue = (page: Page) => page.getByRole("region", { name: "예약 목록" });
export const waiting = (page: Page) => queue(page).getByRole("list", { name: "전송 예약" }).getByRole("listitem");
/** The one with this text, which may stand beside its state and its buttons. */
export const waitingWith = (page: Page, text: string) =>
  waiting(page).filter({ has: page.getByText(text, { exact: true }) });

/** Writes an instruction and puts it behind the others. */
export async function reserve(page: Page, text: string) {
  await composer(page).fill(text);
  // With its key. A refused row has a button of the same name.
  await page.getByRole("button", { name: /^전송 예약 ./ }).click();
  await waitingWith(page, text).waitFor();
}

/** Whether a text was on the screen at any time from now on. */
export async function watchFor(page: Page, text: string): Promise<() => Promise<boolean>> {
  const seen = await page.evaluateHandle((text) => {
    const seen = { it: false };
    new MutationObserver(() => {
      seen.it ||= !!document.body.textContent?.includes(text);
    }).observe(document.body, { childList: true, characterData: true, subtree: true });
    return seen;
  }, text);
  return () => seen.evaluate(({ it }) => it);
}

/**
 * Save the second row before starting the single unfinished edit. While the popup composes a syllable,
 * the main window finds that edit instead of replacing it, then lets both instructions go.
 */
export async function editWhileSent(page: Page, popup: Page, tool: ChatTool) {
  await send(page, "run: true");
  const allow = log(page).getByRole("button", { name: tool.card.allow, exact: true });
  await allow.waitFor();
  for (const text of ["첫 예약", "둘째 예약"]) await reserve(page, text);
  for (const window of [page, popup]) {
    await expect(queue(window)).toContainText("전송 예약 2개");
    await expect(waiting(window)).toContainText(["첫 예약", "둘째 예약"]);
  }
  const button = (window: Page, name: string) => queue(window).getByRole("button", { name, exact: true });
  const box = (window: Page) => queue(window).getByRole("textbox", { name: "예약한 지시" });
  const edit = async (window: Page, text: string) => {
    await waitingWith(window, text).getByRole("button", { name: "고치기", exact: true }).click();
    await expect(box(window)).toBeFocused();
  };

  await edit(page, "둘째 예약");
  await box(page).fill("둘째 고침");
  await button(page, "저장").click();
  await expect(box(page)).toHaveCount(0);
  await expect(waitingWith(page, "둘째 고침")).toBeFocused();
  await waitingWith(popup, "둘째 고침").waitFor();

  await edit(popup, "첫 예약");
  const ime = new Ime(popup, await popup.context().newCDPSession(popup));
  await ime.type(" 고침", { finish: false });
  await expect(queue(popup)).toContainText("차례가 오면 고치기 전의 글이 나갑니다");
  const share = await queue(popup).evaluate(
    (el) => el.getBoundingClientRect().height / el.closest("[data-chat]")!.getBoundingClientRect().height,
  );
  expect(share).toBeLessThanOrEqual(0.4);

  const second = waitingWith(page, "둘째 고침").getByRole("button", { name: "고치기", exact: true });
  await second.click();
  await expect(queue(page)).toContainText("고치던 지시를 먼저 저장하거나 취소하세요.");
  await button(page, "고치던 지시로 이동").click();
  await expect(box(page)).toBeFocused();
  await expect(box(page)).toHaveValue("첫 예약 고침");
  await expect(second).toBeDisabled();
  await button(page, "취소").click();
  await expect(box(page)).toHaveCount(0);
  await expect(box(popup)).toHaveValue("첫 예약 고침");

  await pressAllow(allow);
  await expect(queue(popup)).toContainText("그 사이 이 지시를 보냈습니다. 고친 글은 여기에 있습니다.");
  await expect(box(popup)).toHaveValue("첫 예약 고침");
  await expect(button(popup, "취소")).toBeVisible();
  await expect(button(popup, "저장")).toHaveCount(0);
  await ime.commit();
  await button(popup, "초안으로 옮기기").click();
  await expect(box(popup)).toHaveCount(0);
  await expect(composer(popup)).toBeFocused();
}
