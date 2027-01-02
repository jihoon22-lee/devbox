import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { decodeFrame } from "../src/rpc/frame";
import { answered, begin, composer, incomingChat, log, openChat, popOut, toEnd, wheelTo } from "./chatScreen";
import { CHAT_TOOLS } from "./chatTools";
import { placeOf } from "./frames";
import { submit } from "./measure-chat-fixtures";
import { expect, test } from "./support";

test("restart after a send keeps a request, the reading place and an unsaved note", async ({ page, stack }) => {
  test.setTimeout(55_000);
  const tool = CHAT_TOOLS.find(({ name }) => name === "synthetic")!;
  tool.prepare(stack);
  const asking = join(stack.home, "asking");
  const reading = join(stack.home, "reading");
  const note = join(stack.home, "notes", "beside.md");
  mkdirSync(join(stack.home, "notes"), { recursive: true });
  writeFileSync(note, "before");
  const saves: string[] = [];
  page.on("websocket", (socket) => {
    socket.on("framesent", ({ payload }) => {
      if (typeof payload === "string") return;
      const message = JSON.parse(new TextDecoder().decode(decodeFrame(payload).body));
      if (message.method === "documents.save") saves.push(message.params.text);
    });
  });

  const command = "run: touch approved";
  const first = await begin(stack, tool, asking, "asking", command);
  await openChat(page, stack, first);
  const popup = await popOut(page);
  const card = log(popup).getByRole("article", { name: "승인 요청" });
  await expect(card.getByRole("button", { name: tool.card.allow })).toBeVisible();
  await composer(popup).fill("보내지 않은 초안");

  const initial = "many: 80";
  const { id, select } = await incomingChat(page, "asking", "reading", (title) =>
    begin(stack, tool, reading, title, initial),
  );
  await select();
  await answered(page, initial);
  await page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name: "노트", exact: true }).click();
  await page.getByRole("button", { name: "beside 메뉴", exact: true }).click();
  await page.getByRole("menuitem", { name: "현재 칸 오른쪽으로" }).click();
  const editor = page.getByRole("textbox", { name: "노트 편집기" });
  await expect(editor).toHaveAttribute("aria-readonly", "false");
  const anchor = "행 48";
  await wheelTo(page, anchor, "up");
  const place = await placeOf(page, anchor);
  const old = await stack.hello();
  expect((await stack.rpc("agents.conversation", { id })).turn).toBeNull();
  expect((await stack.rpc("agents.conversation", { id: first })).requests).toHaveLength(1);
  await editor.click();
  await page.keyboard.press("Control+End");
  await page.keyboard.insertText(" 아직 쓰는 중");

  // Submit from another client without blurring the editor. Stop on acceptance, before the answer ends.
  const sent = "slow: 3";
  await submit(stack, id, sent);
  await expect
    .poll(async () => (await stack.rpc("agents.conversation", { id })).turn?.by, { intervals: [10] })
    .toBe("user");
  expect(readFileSync(note, "utf8")).toBe("before");
  expect(saves).toEqual([]);
  await stack.stopDaemon();
  await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
  await stack.startDaemon();
  expect(await stack.hello()).not.toBe(old);
  await expect(page.getByText("데몬 연결됨")).toBeVisible({ timeout: 15_000 });

  const text = "before 아직 쓰는 중";
  await expect(editor).toContainText(text);
  await expect.poll(() => readFileSync(note, "utf8"), { timeout: 10_000 }).toBe(text);
  await expect(log(page)).toHaveAttribute("data-following", "false");
  expect(Math.abs((await placeOf(page, anchor)) - place)).toBeLessThanOrEqual(1);
  await toEnd(page).click();
  await answered(page, sent);
  await expect(log(page).getByText(sent, { exact: true })).toHaveCount(1);
  const timeline = (await stack.rpc("agents.timeline", { id })).items;
  expect(timeline.filter(({ body }) => body.kind === "user" && body.text === sent)).toHaveLength(1);

  const trace = (folder: string) =>
    tool.received(stack, folder).filter(({ what }) => what === "instruct" || what === "steer" || what === "answer");
  const instruction = (text: string) => ({ what: "instruct", text, command: false });
  expect(trace(reading)).toEqual([instruction(initial), instruction(sent)]);
  expect(trace(asking)).toEqual([instruction(command)]);
  expect(existsSync(join(asking, "approved"))).toBe(false);
  await expect(composer(popup)).toContainText("보내지 않은 초안");
  await expect(card).toHaveCount(1);
  expect((await stack.rpc("agents.conversation", { id: first })).requests).toHaveLength(1);
  await tool.refuse(popup);
  await answered(popup, command);
  expect(trace(asking)).toEqual([instruction(command), { what: "answer" }]);
  expect(existsSync(join(asking, "approved"))).toBe(false);
  // One that the stop cut off is sent again.
  expect(new Set(saves)).toEqual(new Set([text]));
});
