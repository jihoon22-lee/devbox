import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { agentHosts } from "./pane-shutdown";
import { expect, test } from "./support";

/** Which process runs under this number, or nothing once it has ended. */
function running(pid: number) {
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
    return ["Z", "X"].includes(fields[0]!) ? undefined : fields[19];
  } catch {
    return undefined;
  }
}

interface Received {
  argv?: string[];
  open?: object;
  spawned?: number;
  command?: { type: string; content?: { text: string } };
}

test("a conversation outlives the daemon and ends with what it started", async ({ page, stack }) => {
  test.slow();
  const go = join(stack.home, "go");
  const event = (type: string, value: object) => ({ event: { type, value } });
  const item = (key: string, body: object) =>
    event("item", { key, turn: "$turn", open: true, body: { ...body, kind: key } });
  // The answer to a request names no turn, so `$turn` stands for nothing in its rule.
  writeFileSync(
    stack.chatScript,
    JSON.stringify([
      {
        on: "instruct",
        do: [
          event("accepted", { instruction: "$id" }),
          event("turnStarted", { turn: "$turn", by: "user", quiet: false }),
          item("answer", { text: "", questions: [] }),
          event("append", { key: "answer", text: "half " }),
          item("request", {
            id: "request",
            ask: { type: "permission", action: "command", subject: "echo hi" },
            answers: ["allowOnce", "refuse"],
            complete: true,
            state: { type: "open" },
          }),
        ],
      },
      {
        on: "answer",
        do: [
          event("requestClosed", { request: "$request" }),
          { spawn: ["sleep", "300"] },
          { waitFor: go },
          event("append", { key: "answer", text: "done" }),
          event("closed", { key: "answer", status: "done" }),
          event("turnEnded", { turn: "g1-t1", end: { type: "completed" } }),
        ],
      },
    ]),
  );
  const received = (): Received[] => {
    const lines = readFileSync(`${stack.chatScript}.received.jsonl`, "utf8").split("\n");
    // The last one may still be on its way.
    return lines.slice(0, -1).map((line) => JSON.parse(line));
  };
  const commands = (type: string) => received().filter((line) => line.command?.type === type);

  // A real tool may be installed on this PC: the dialog must not ask one what it can do.
  await page.addInitScript(() => localStorage.setItem("devbox.lastProfile", "fake"));
  await page.goto(`/agents?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  expect((await stack.rpc("projects.list", {})).items).toEqual([]);

  await page.keyboard.press("Control+Shift+N");
  const start = page.getByRole("dialog", { name: "새 에이전트 작업", exact: true });
  await start.getByRole("radio", { name: "독립 폴더", exact: true }).check();
  await start.getByRole("combobox", { name: "도구", exact: true }).click();
  await page.getByRole("option", { name: "Chat Fake", exact: true }).click();
  await expect(start.getByRole("radio", { name: "대화", exact: true })).toBeChecked();
  await start.getByLabel("지시문", { exact: true }).fill("first");
  await start.getByRole("button", { name: "시작", exact: true }).click();

  const detail = page.getByRole("article", { name: "에이전트 작업 상세" });
  await expect(detail.getByRole("tab", { name: "대화", exact: true })).toHaveAttribute("aria-selected", "true");
  const pane = page.locator('[data-pane-target^="agent:"][data-active]');
  const id = (await pane.getAttribute("data-pane-target"))?.slice("agent:".length) as string;
  const task = await stack.rpc("agents.get", { id });
  expect((await stack.rpc("terminal.list", { projectId: null })).items).toEqual([]);

  // Everything the request changes on the screen is there before the wait: a button that moves waits again.
  const log = detail.getByRole("log", { name: "대화" });
  await expect(log).toContainText("half");
  await expect(log).toContainText("명령을 실행하려고 합니다");
  await expect(log).toContainText("echo hi");
  await expect(detail.getByRole("button", { name: "요청 보기", exact: true })).toBeVisible();
  // A press within 500 ms is ignored. The app looks for a move each 100 ms, so it may count from later.
  const shown = await page.evaluate(() => performance.now());
  await page.waitForFunction((from) => performance.now() - from > 700, shown);
  await log.getByRole("button", { name: "이번만 허용", exact: true }).click();
  await expect.poll(() => received().find((line) => line.spawned)).toBeDefined();
  const sleep = received().find((line) => line.spawned)?.spawned as number;
  const alive = running(sleep);
  expect(alive).toBeDefined();

  // The daemon ends and comes back while the tool is in the middle of its answer.
  const queue = detail.getByRole("region", { name: "예약 목록" });
  await detail.getByRole("textbox", { name: "에이전트에게 보낼 지시" }).fill("second");
  await detail.getByRole("button", { name: /^전송 예약/ }).click();
  await expect(queue).toContainText("second");
  const [host] = agentHosts(stack.instance);
  expect(host).toBeDefined();
  await stack.stopDaemon();
  await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
  await stack.startDaemon();
  await expect(queue).toContainText("Devbox가 다시 시작되어 보낼 지시를 멈췄습니다");
  expect(agentHosts(stack.instance).map(({ pid, started }) => [pid, started])).toEqual([[host?.pid, host?.started]]);
  writeFileSync(go, "");
  await expect(log.getByText("half done", { exact: true })).toHaveCount(1);
  await expect(log.getByText("half", { exact: true })).toHaveCount(0);
  await queue.getByRole("button", { name: "계속", exact: true }).click();
  await expect(log).toContainText("echo: second");
  await expect(queue).toHaveCount(0);

  // What the tool left running is named before it ends.
  // A pane of this height folds the head of the task away.
  await detail.getByRole("button", { name: "작업 정보" }).click();
  await detail.getByRole("button", { name: "더 보기" }).click();
  await page.getByRole("menuitem", { name: "세션 끝내기", exact: true }).click();
  const end = page.getByRole("dialog", { name: "세션 끝내기 · first", exact: true });
  const left = page.getByRole("dialog", { name: "아직 실행 중인 작업이 있습니다", exact: true });
  await end.getByRole("button", { name: "세션 끝내기", exact: true }).click();
  await expect(left.getByRole("listitem")).toHaveText(["sleep 300"]);
  await left.getByRole("button", { name: "취소", exact: true }).click();
  await expect(left).toBeHidden();
  expect(running(sleep)).toBe(alive);
  await end.getByRole("button", { name: "세션 끝내기", exact: true }).click();
  await left.getByRole("button", { name: "모두 끝내고 세션 끝내기", exact: true }).click();
  // The dialog in front first: one that is covered counts as hidden.
  await expect(left).toBeHidden();
  await expect(end).toBeHidden();
  expect((await stack.rpc("agents.get", { id })).closedHow).toBe("ended");

  // The closed conversation is read from the daemon again.
  await page.reload();
  await detail.getByRole("tab", { name: "대화", exact: true }).click();
  for (const text of ["first", "half done", "echo hi", "second", "echo: second"])
    await expect(log.getByText(text, { exact: true })).toHaveCount(1);
  await expect(detail.getByRole("textbox", { name: "에이전트에게 보낼 지시" })).toHaveCount(0);

  // The dialog asks the tool what it can do as well, without that argument.
  expect(received().filter((line) => line.argv?.includes("--session-id"))).toHaveLength(1);
  expect(received().filter((line) => line.open)).toHaveLength(1);
  expect(commands("instruct").map((line) => line.command?.content?.text)).toEqual(["first", "second"]);
  expect(commands("answer")).toHaveLength(1);
  await expect.poll(() => running(sleep)).not.toBe(alive);
  await expect.poll(() => agentHosts(stack.instance)).toEqual([]);
  expect(existsSync(task.workdir)).toBe(true);
  expect(existsSync(join(task.workdir, ".git"))).toBe(false);
  expect((await stack.rpc("projects.list", {})).items).toEqual([]);
});
