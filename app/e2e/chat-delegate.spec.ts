import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { answered, composer, log, openChat, pressAllow, send, taskRow } from "./chatScreen";
import { beginDelegation } from "./chatTools";
import { expect as check, test } from "./support";

const expect = check.configure({ timeout: 12_000 });

const start = (target: string, instruction: string) => ["start_child", { target, instruction }];
const calls = (...batch: ReturnType<typeof start>[]) => "calls: " + JSON.stringify(batch);
test.describe.configure({ timeout: process.env.CI ? 90_000 : 135_000 });

test("delegate", async ({ page, context, stack }) => {
  const { id, received, idle, delegate } = await beginDelegation(page, stack, "in chat");
  const other = await context.newPage();
  await openChat(other, stack, id);
  const strip = (text: string) => other.getByRole("button", { name: "맡긴 작업 " + text });
  const child = other.getByRole("group", { name: "run: printf checked", exact: true });

  await test.step("four starts, two seats", async () => {
    const review = start("t1", "run: printf checked");
    const slow = start("t2", "slow: 120");
    await delegate(page, calls(review, slow, slow, slow));
    await expect(log(page)).toContainText("Started child-1");
    await expect(strip("2/3 · 실행 중 2")).toBeVisible();
    await expect(log(page)).toContainText("Started child-2");
    await expect.poll(async () => (await log(page).textContent())?.match(/2 children are running/g)?.length).toBe(2);
    await idle();
  });

  await test.step("answer on the child's card and collect the result", async () => {
    await page.getByRole("button", { name: "요청 보기", exact: true }).click();
    await pressAllow(log(page).getByRole("button", { name: "이번만 허용", exact: true }));
    await answered(page, "run: printf checked");
    await expect(child).toContainText("끝났습니다");
    await delegate(other, 'call: child_status {"child":"child-1"}');
    await expect(log(other)).toContainText("echo: run: printf checked");
    await idle();
    await other.getByRole("group", { name: "slow: 120", exact: true }).getByRole("button", { name: "중단" }).click();
    await expect(strip("2/3 · 실행 중 0")).toBeVisible();
    await delegate(other, 'call: child_status {"child":"child-2"}');
    await expect(log(other)).toContainText("The child was interrupted.");
    await idle();
  });

  await test.step("one quote in both drafts, no new turn", async () => {
    const before = received();
    await send(page, "두 번째 검토");
    await answered(page, "두 번째 검토");
    await expect(other.getByText("‘run: printf checked’가 끝났습니다.")).toBeVisible();
    await taskRow(page, "맡기는 대화").click();
    await expect(page.getByRole("button", { name: "작업 위임: 켜짐", exact: true })).toBeVisible();
    await other.getByRole("button", { name: "run: printf checked 지시에 넣기", exact: true }).click();
    for (const window of [other, page]) {
      await expect(window.locator("[data-quote]")).toHaveCount(1);
      await expect(window.locator("[data-quote]")).toContainText("echo: 두 번째 검토");
    }
    expect((await stack.rpc("agents.conversation", { id })).turn).toBeNull();
    expect(received()).toEqual(before);
  });
});

test("delegate: stop, restart and continue", async ({ page, context, stack }) => {
  const { id, folder, received, idle, delegate } = await beginDelegation(page, stack, "at start");
  const strip = (text: string) => page.getByRole("button", { name: "맡긴 작업 " + text });
  const child = page.getByRole("group", { name: "첫 검토", exact: true });
  await delegate(page, calls(start("t1", "첫 검토"), start("t2", "첫 시험")));
  await expect(log(page)).toContainText("Started child-2");
  await strip("2/3 · 실행 중 0").click();
  await expect(child).toContainText("끝났습니다");
  await idle();
  const first = (await stack.rpc("agents.children", { id })).children[0]!.task!;
  const worker = await context.newPage();
  await openChat(worker, stack, first);

  await test.step("stop both before sending the replacement", async () => {
    // The shell publishes its PID, then waits for input before creating the next file.
    await send(worker, "shell: mkfifo gate && echo $$ > writer && read -r < gate && touch late");
    const writer = join(folder, "writer");
    await expect.poll(() => existsSync(writer) && readFileSync(writer, "utf8").trim()).toMatch(/^\d+$/);
    const pid = readFileSync(writer, "utf8").trim();
    expect(existsSync(`/proc/${pid}`)).toBe(true);
    await expect(child).toContainText("실행 중");
    const before = received();
    await send(page, "slow: 120");
    await expect(log(page)).toContainText("느림");
    await composer(page).fill("새 지시");
    await page.getByRole("button", { name: "중단하고 보내기", exact: true }).click();
    const confirm = page.getByRole("dialog", { name: "중단하고 보낼까요?" });
    await expect(confirm).toContainText("검토");
    await confirm.getByRole("button", { name: "중단하고 보내기" }).click();
    await expect(log(page)).toContainText("답변을 중단했습니다");
    await expect(log(worker)).toContainText("답변을 중단했습니다");
    await expect(child).toContainText("중단했습니다");
    await answered(page, "새 지시");
    await idle();
    expect(received()).toEqual([...before, "slow: 120", "새 지시"]);
    await expect.poll(() => existsSync(`/proc/${pid}`)).toBe(false);
  });

  await test.step("a restart and a continuation keep the spent starts", async () => {
    await delegate(page, calls(start("t2", "마지막")));
    await expect(strip("3/3 · 실행 중 0")).toBeVisible();
    await idle();
    await stack.stopDaemon();
    await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
    await stack.startDaemon();
    await expect(page.getByText("데몬 연결됨")).toBeVisible();
    await expect(strip("3/3 · 실행 중 0")).toBeVisible();
    await delegate(page, calls(start("t2", "한 번 더")));
    await expect(log(page)).toContainText("All 3 starts of this conversation are used.");
    await idle();
    expect(existsSync(join(folder, "late"))).toBe(false);
    await stack.rpc("agents.close", { id, stopRunning: false });
    await page.getByRole("group", { name: "지난 대화" }).getByRole("button", { name: "이어서 하기" }).click();
    const resume = page.getByRole("dialog", { name: "이어서 하기" });
    // The earlier permission is never inherited. Pick one to see the line's budget.
    await resume.getByRole("button", { name: /^권한 도구 설정대로/ }).click();
    await page.getByRole("menuitemradio", { name: /^실행 전에 묻기/ }).click();
    await resume.getByRole("button", { name: "시작", exact: true }).click();
    // The delegation dialog takes a snapshot. Wait for the tool to report the selected permission.
    const settings = page.getByRole("group", { name: "대화 설정" });
    await expect(settings.getByRole("button", { name: "권한: 실행 전에 묻기", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "작업 위임: 꺼짐", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "작업 위임" })).toContainText("3번 썼습니다. 0번 남았습니다.");
  });
});
