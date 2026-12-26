import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { decodeFrame } from "../src/rpc/frame";
import { expect, test } from "./support";

const searchUrl = (gateway: string) => `/search?gateway=${encodeURIComponent(gateway)}&renderer=dom`;

test("Hangul partial note search opens the matching note", async ({ page, stack }) => {
  const vault = join(stack.home, "notes");
  mkdirSync(vault, { recursive: true });
  const file = join(vault, "restart.md");
  const prefix = "---\r\ntitle: owned note\r\ntags: [운영]\r\n---\r\n" + "\r\n".repeat(200);
  writeFileSync(file, prefix + "데몬재시작을 확인합니다.\r\n");
  writeFileSync(join(vault, "z.md"), "# 기록\n" + "기록 ".repeat(500) + "데몬재시작을 확인합니다.\n");
  // Change the file just before the second claim reaches the daemon. The result cannot refresh first.
  let change = false;
  await page.routeWebSocket(/\/ws\?token=/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      if (change && typeof message !== "string" && message[4] === 0) {
        const request = JSON.parse(new TextDecoder().decode(decodeFrame(message).body));
        if (request.method === "documents.claim" && request.params.key.path === "restart.md") {
          writeFileSync(file, prefix + "고친 글\r\n");
          change = false;
        }
      }
      server.send(message);
    });
  });
  await expect
    .poll(async () => (await stack.rpc("search.notes", { text: "재시작", limit: 20 })).items.length, { timeout: 10000 })
    .toBe(2);
  await page.goto(searchUrl(stack.gatewayUrl));
  await page.getByRole("textbox", { name: "검색어" }).fill("재시작");
  await page.getByRole("button", { name: "검색", exact: true }).click();
  const rows = page.getByRole("region", { name: "노트 검색 결과" }).getByRole("button");
  await expect(rows.locator("small")).toHaveText(["restart.md", "z.md"]);
  await expect(rows.first().locator("mark")).toHaveText("재시작");
  const result = page.getByRole("button", { name: /owned note.*restart.md/ });
  const open = page.getByRole("button", { name: "노트 열기" });
  await result.click();
  await open.click();
  const editor = page.getByRole("textbox", { name: "노트 편집기" });
  await expect(editor).toContainText("데몬재시작");
  await expect(page.locator('article h2[title="restart.md"]')).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.getSelection()?.toString())).toBe("재시작");
  await expect(editor.locator(".cm-line", { hasText: "데몬재시작" })).toBeInViewport();

  await page.getByRole("button", { name: "restart 닫기" }).click();
  await result.click();
  change = true;
  await open.click();
  await expect(page.locator(".cm-search input").first()).toHaveValue("재시작");
  await expect.poll(() => editor.evaluate((el) => el.closest(".cm-scroller")?.scrollTop)).toBe(0);
});

test("a project code result opens a read-only preview", async ({ page, stack }) => {
  await stack.gammaProjectId();
  writeFileSync(join(stack.home, "projects/gamma/owned-search.ts"), "export const ownedSearchMarker = true;\n");
  await page.goto(searchUrl(stack.gatewayUrl));
  await page.getByRole("textbox", { name: "검색어" }).fill("ownedSearchMarker");
  await page.getByRole("button", { name: "검색", exact: true }).click();
  await page.getByRole("button", { name: /owned-search.ts/ }).click();
  const preview = page.getByRole("textbox", { name: "검색 결과 코드" });
  await expect(preview).toContainText("ownedSearchMarker");
  await expect(preview).toHaveAttribute("aria-readonly", "true");
});
