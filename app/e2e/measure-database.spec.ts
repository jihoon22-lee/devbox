import { join } from "node:path";
import type { Page } from "@playwright/test";
import { databaseVault, recordSets } from "./database-vault";
import { attachJson, WAIT_MS } from "./measure";
import { expect, test } from "./support";

test.skip(!process.env.DEVBOX_MEASURE, "측정할 때만 실행한다");

declare global {
  interface Window {
    databasePaint?: Promise<number>;
  }
}
type Destination = "전체" | "상태별";
const tab = (page: Page, name: Destination) =>
  page.getByRole("tablist", { name: "보기", exact: true }).getByRole("tab", { name, exact: true });

// Ignore stale cached rows. Confirm that a visible first row and the focus target
// are still in place after the browser has had a chance to paint this frame.
async function switchTo(page: Page, name: Destination, value: string) {
  await tab(page, name).evaluate(
    (button, { value, board, wait }) => {
      const row = board ? '[data-board-card] button[aria-label="r0000"]' : '[role="grid"] [aria-rowindex="2"]';
      const control = board
        ? '[data-board-card] button[tabindex="0"]'
        : '[role="gridcell"][aria-selected="true"][tabindex="0"]';
      window.databasePaint = new Promise<number>((resolve) => {
        button.addEventListener(
          "click",
          (event) => {
            const start = event.timeStamp;
            const visible = (element: HTMLElement) => {
              const box = element.getBoundingClientRect();
              return (
                box.height > 0 &&
                box.width > 0 &&
                box.bottom > 0 &&
                box.top < innerHeight &&
                box.left < innerWidth &&
                box.right > 0
              );
            };
            const check = () => {
              if (performance.now() - start > wait) {
                resolve(-1);
                return;
              }
              const found = document.querySelector<HTMLElement>(row);
              const item = board ? found?.closest<HTMLElement>("[data-board-card]") : found;
              const target = board ? found : document.querySelector<HTMLElement>(control);
              if (
                !item?.textContent?.includes(value) ||
                !visible(item) ||
                !target ||
                target.tabIndex !== 0 ||
                !visible(target) ||
                target.matches(':disabled,[aria-disabled="true"]')
              ) {
                requestAnimationFrame(check);
                return;
              }
              target.focus({ preventScroll: true });
              const channel = new MessageChannel();
              channel.port1.onmessage = () => {
                channel.port1.close();
                if (document.activeElement !== target || !item.isConnected || !item.textContent?.includes(value))
                  requestAnimationFrame(check);
                else resolve(performance.now() - start);
              };
              channel.port2.postMessage(0);
            };
            requestAnimationFrame(check);
          },
          { once: true, capture: true },
        );
      });
    },
    { value, board: name === "상태별", wait: WAIT_MS },
  );
  await tab(page, name).click();
  const elapsed = await page.evaluate(() => window.databasePaint!);
  if (elapsed <= 0) throw new Error("No painted and focusable database view");
  return elapsed;
}

for (const count of [1000, 5000] as const) {
  test("database view switch with " + count + " rows", async ({ page, stack }, info) => {
    test.setTimeout(40 * 60_000);
    await stack.stopDaemon();
    const data = databaseVault(join(stack.home, "notes"), count);
    await stack.startDaemon();
    await page.goto("/notes?gateway=" + encodeURIComponent(stack.gatewayUrl) + "&renderer=dom&path=" + data.name);
    const table = page.getByRole("grid", { name: "데이터베이스의 표" });
    await expect(table).toHaveAttribute("aria-rowcount", String(count + 1), { timeout: 60_000 });
    await expect(table).toContainText(data.token());
    // Check both paths before recording samples.
    await switchTo(page, "상태별", data.changeFirst());
    await switchTo(page, "전체", data.token());
    await switchTo(page, "상태별", data.token());
    await switchTo(page, "전체", data.token());
    const cases = [];
    for (const fresh of [true, false]) {
      for (const to of ["상태별", "전체"] as const) {
        const from = to === "전체" ? "상태별" : "전체";
        const result = await recordSets(async () => {
          if ((await tab(page, from).getAttribute("aria-selected")) !== "true")
            await switchTo(page, from, data.token());
          const value = fresh ? data.changeFirst() : data.token();
          // An outside change is announced in groups of 300 ms and has its own limit of a second. What counts
          // here is the read of a view that was not loaded since: begin when the shown view has the new value.
          if (fresh) {
            const board = from === "상태별";
            const first = page.locator(
              board
                ? '[data-board-card]:has(button[aria-label="r0000"])'
                : '[role="grid"][aria-label="데이터베이스의 표"] [aria-rowindex="2"]',
            );
            await expect(first).toContainText(value, { timeout: WAIT_MS });
          }
          return switchTo(page, to, value);
        });
        cases.push({ from, to, fresh, ...result });
        await attachJson(info, "database-" + count, {
          environment: "WSL Chromium",
          fixture: data.fixture,
          targetP95Ms: count === 1000 ? 300 : null,
          cases,
        });
      }
    }
  });
}
