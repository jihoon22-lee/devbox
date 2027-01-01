import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { answered, composer, openChat } from "./chatScreen";
import { useWords } from "./measure";
import { expect, test } from "./support";

test("a reviewed workflow survives an edit, a second window and a stale confirmation", async ({ page, stack }) => {
  await stack.agentsPage(page);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const add = async (type: string) => {
    await page.getByLabel("추가할 단계 종류").selectOption(type);
    await button("단계 추가").click();
  };
  await button("워크플로").click();
  await button("새 워크플로").click();
  await page.getByLabel("워크플로 이름").fill("오늘의 검토");
  await add("confirm");
  await page.getByLabel("확인 질문").fill("변경한 내용을 확인했나요?");
  await add("record");
  await page.getByRole("checkbox", { name: /1\. 사용자 확인/ }).check();
  await button("저장 내용 확인").click();
  await button("확인하고 저장").click();
  await button("실행 미리 보기").click();
  await expect(page.getByRole("dialog", { name: "실행 미리 보기" })).toContainText("변경한 내용을 확인했나요?");
  await button("확인하고 시작").click();
  await button("승인").click();
  const pending = page.getByRole("dialog", { name: "이 단계 승인" });
  await expect(pending).toBeVisible();
  const list = await stack.rpc("workflows.list", { task: null, before: null });
  expect(list.runs).toHaveLength(1);
  const first = list.runs[0]!;
  const draft = await stack.rpc("workflows.definition", { id: first.definition.id });
  const edit = await stack.rpc("workflows.save", { ...draft, name: "다음 검토" });
  expect(edit.version).toBe(2);
  const paused = await stack.rpc("workflows.pause", { id: first.id, expect: first.change });
  await expect(pending).toBeHidden();
  await expect(button("계속")).toBeEnabled();
  await expect(button("승인")).toHaveCount(0);
  expect(paused.steps[0]?.state).toBe("awaiting");
  await stack.rpc("workflows.resume", { id: first.id, expect: paused.change });
  await button("승인").click();
  await button("이 단계 승인").click();
  await expect(button("노트 초안 복사")).toBeVisible();
  const done = await stack.rpc("workflows.run", { id: first.id });
  expect(done.definition).toEqual(draft);
  expect(done.state).toBe("completed");
  expect(done.steps[1]?.draft).toContain("사용자 확인 · 성공");
  expect(done.steps.every((step) => step.requestId === null)).toBeTruthy();
  expect((await stack.rpc("agents.list", { includeClosedHours: 24 })).items).toHaveLength(0);
});

test("a single grant can be reviewed and revoked without bypassing a manual gate", async ({ page, stack }) => {
  const projectId = await stack.gammaProjectId();
  const saved = await stack.rpc("workflows.save", {
    id: randomUUID(),
    name: "단계 허용",
    version: 0,
    steps: [
      { id: "gate", label: "시작 확인", needs: [], action: { type: "confirm", question: "시작할까요?" } },
      {
        id: "review",
        label: "검토",
        needs: [{ step: "gate", on: "success" }],
        action: {
          type: "agent",
          projectId,
          profile: "chat",
          baseBranch: null,
          instruction: "내용을 검토하세요.",
          share: [],
        },
      },
    ],
  });
  const preview = await stack.rpc("workflows.preview", { id: saved.id });
  const run = await stack.rpc("workflows.start", { id: saved.id, requestId: randomUUID(), expect: preview.expect });
  await stack.agentsPage(page);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("워크플로").click();
  await button("단계 허용 진행 보기").click();
  await button("자동 실행 관리").click();
  await expect(page.getByRole("checkbox", { name: "1. 시작 확인 자동 실행" })).toHaveCount(0);
  const target = page.getByRole("checkbox", { name: "2. 검토 자동 실행" });
  await expect(target).not.toBeChecked();
  await target.check();
  await button("자동 실행 미리 보기").click();
  await expect(page.getByRole("dialog", { name: "자동 실행 허용 확인" })).toContainText("내용을 검토하세요.");
  const read = () => stack.rpc("workflows.grants", { runId: run.id, task: null, before: null });
  expect((await read()).items).toHaveLength(0);
  await button("확인하고 자동 실행 허용").click();
  await expect.poll(async () => (await read()).items[0]?.phase).toBe("armed");
  await button("허용 철회").click();
  await button("자동 실행 철회").click();
  await expect.poll(async () => (await read()).items[0]?.phase).toBe("revoked");
  const after = await stack.rpc("workflows.run", { id: run.id });
  expect(after.steps.every((p) => p.requestId === null)).toBe(true);
  expect((await stack.rpc("agents.list", { includeClosedHours: 24 })).items).toHaveLength(0);
});

// Exercise the real app-only boundary and fake host. No provider login,
// external endpoint or user tool. The unsent IME draft stays in the renderer.
test("an approved synthetic follow-up reaches its own conversation only once across recovery", async ({
  page,
  stack,
}) => {
  useWords(stack);
  const projectId = await stack.gammaProjectId();
  const recipe = await stack.rpc("workflows.save", {
    id: randomUUID(),
    version: 0,
    name: "한 번만 지시",
    steps: [
      {
        id: "first",
        label: "테스트 대화",
        needs: [],
        action: { type: "agent", profile: "chat", projectId, baseBranch: null, instruction: "처음 확인", share: [] },
      },
    ],
  });
  const review = await stack.rpc("workflows.preview", { id: recipe.id });
  const run = await stack.rpc("workflows.start", { id: recipe.id, requestId: randomUUID(), expect: review.expect });
  const agent = {
    id: randomUUID(),
    scope: { type: "workflow" as const, run: run.id, change: run.change, steps: ["first"] },
    expiresMs: Date.now() + 120000,
    notBeforeMs: null,
    maxCalls: 1,
    allowTransfer: false,
  };
  const selected = await stack.rpc("workflows.automation_preview", agent);
  await stack.rpc("workflows.grant", { request: agent, expect: selected.expect });
  const first = () => stack.rpc("workflows.run", { id: run.id });
  await expect.poll(async () => (await first()).state, { timeout: 15000 }).toBe("completed");
  const task = (await first()).steps[0]!.task!;
  await openChat(page, stack, task);
  await answered(page, "처음 확인");
  const draft = "보내지 않은 메모";
  await composer(page).fill(draft);
  // The composer is a contenteditable editor. Assert its visible document,
  // including that no generated instruction was appended to the draft.
  await expect(composer(page)).toHaveText(draft);
  const instruction = "허용한 후속 지시";
  const request = {
    id: randomUUID(),
    scope: { type: "task" as const, task, trigger: { type: "atTime" as const }, instruction },
    expiresMs: Date.now() + 120000,
    notBeforeMs: Date.now() + 6000,
    maxCalls: 1,
    allowTransfer: false,
  };
  const { expect: stamp } = await stack.rpc("workflows.automation_preview", request);
  const grant = () => stack.rpc("workflows.grant", { request, expect: stamp });
  const accepted = await grant();
  expect(accepted.phase).toBe("armed");
  expect((await grant()).id).toBe(accepted.id);
  const current = () => stack.rpc("workflows.run", { id: accepted.runId });
  await expect.poll(async () => (await current()).state, { timeout: 15000 }).toBe("completed");
  await answered(page, instruction);
  await expect(composer(page)).toHaveText(draft);
  const messages = () =>
    readFileSync(stack.chatScript + ".received.jsonl", "utf8")
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line).command)
      .filter((command) => command?.type === "instruct" || command?.type === "steer");
  const actual = messages();
  expect(actual).toHaveLength(2);
  expect(actual[1]?.content?.text).toBe(instruction);
  expect(JSON.stringify(actual)).not.toContain(draft);
  const previous = await stack.hello();
  await stack.stopDaemon();
  await expect(page.getByText("다시 연결 중", { exact: true })).toBeVisible();
  await stack.startDaemon();
  expect(await stack.hello()).not.toBe(previous);
  // A welcome can arrive before the daemon has finished recovery. Read
  // the original grant without asking the recovering process to write.
  const history = await stack.rpc("workflows.grants", { task, runId: accepted.runId, before: null });
  expect(history.items.map((row) => row.id)).toEqual([accepted.id]);
  const receipt = history.items[0]!;
  expect(receipt.phase).toBe("consumed");
  expect(receipt.used).toBe(1);
  expect(receipt.deliveries).toHaveLength(1);
  expect(receipt.deliveries[0]?.requestId).toBe(actual[1]?.id);
  expect(receipt.deliveries[0]?.requestId).toBe((await current()).steps[0]?.requestId);
  await expect(page.getByText("데몬 연결됨")).toBeVisible({ timeout: 15_000 });
  await expect(composer(page)).toHaveText(draft);
  const { items } = await stack.rpc("agents.timeline", { id: task });
  expect(items.filter(({ body }) => body.kind === "user" && body.text === instruction)).toHaveLength(1);
  expect(messages()).toEqual(actual);
});
