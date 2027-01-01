import type { Locator, Page } from "@playwright/test";
import { type ConnectionPeer, test } from "./connection-fixture";
import { expect, type Stack } from "./support";

const button = (dialog: Locator, name: string) => dialog.getByRole("button", { name, exact: true });
const receipt = (dialog: Locator) => dialog.getByRole("region", { name: "처리 상태" });
const result = (dialog: Locator) => dialog.getByRole("region", { name: "외부 작업 결과" });

async function open(page: Page) {
  await page.getByRole("button", { name: "외부 에이전트", exact: true }).click();
  return page.getByRole("dialog", { name: "외부 에이전트", exact: true });
}

async function save(dialog: Locator, endpoint: string, write: boolean) {
  const permission = dialog.getByRole("checkbox", { name: "쓰기 허용" });
  await expect(permission).not.toBeChecked();
  if (write) await permission.check();
  await button(dialog, "저장 내용 확인").click();
  const summary = dialog.getByRole("region", { name: "저장할 연결" });
  await expect(summary).toContainText(endpoint);
  await expect(summary).toContainText(write ? "쓰기 허용" : "읽기 전용");
  await button(dialog, "연결 저장").click();
  await expect(button(dialog, "연결 확인")).toBeEnabled();
  await expect(button(dialog, "새 메시지")).toHaveCount(0);
}

async function register(page: Page, peer: ConnectionPeer, protocol: "a2a" | "agUi") {
  const dialog = await open(page);
  await button(dialog, "연결 등록").click();
  await dialog.getByLabel("연결 이름", { exact: true }).fill("모의 서버");
  await dialog.getByRole("combobox", { name: "연결 방식", exact: true }).selectOption(protocol);
  await dialog.getByLabel("요청 URL", { exact: true }).fill(peer.endpoint);
  await save(dialog, peer.endpoint, protocol === "agUi");
  expect(peer.requests).toEqual([]);
  await button(dialog, "연결 확인").click();
  return dialog;
}

async function preview(dialog: Locator, peer: ConnectionPeer, text: string) {
  await button(dialog, "새 메시지").click();
  await dialog.getByLabel("보낼 메시지").fill(text);
  await button(dialog, "전송 내용 확인").click();
  const review = dialog.getByRole("region", { name: "외부 요청 작성" });
  await expect(review.getByText(peer.endpoint, { exact: true })).toBeVisible();
  await expect(review.getByText(text, { exact: true })).toBeVisible();
  await expect(button(dialog, "한 번 전송")).toBeEnabled();
}

async function history(stack: Stack) {
  const { items } = await stack.rpc("connections.list", { after: null });
  expect(items).toHaveLength(1);
  return (await stack.rpc("connections.history", { id: items[0]!.id, origin: null, before: null })).items;
}

test("A2A allows read-only lookup and never repeats an approved send after losing the response", async ({
  page,
  stack,
  peer,
}) => {
  await stack.agentsPage(page);
  const dialog = await register(page, peer, "a2a");
  await expect(dialog).toContainText("조회 전용");
  await expect(button(dialog, "새 메시지")).toHaveCount(0);
  await button(dialog, "원격 작업 조회").click();
  await button(dialog, "job-1 가져오기").click();
  await expect(receipt(dialog)).toContainText("조회 · 실행 중");
  await expect(result(dialog)).toContainText("모의 조회 산출물");
  await expect(button(dialog, "원격 취소")).toHaveCount(0);
  const card = "GET /.well-known/agent-card.json";
  const reads = [card, "GET /work/tasks", "GET /work/tasks/job-1"];
  expect(peer.requests).toEqual(reads);

  await button(dialog, "연결 편집").click();
  await save(dialog, peer.endpoint, true);
  await button(dialog, "연결 확인").click();
  const text = "한 번만 검토해 주세요.";
  await preview(dialog, peer, text);
  expect(peer.requests).toEqual([...reads, card]);
  await button(dialog, "한 번 전송").click();
  await expect(receipt(dialog)).toContainText("메시지 전송 · 결과 확인 필요");
  await expect(receipt(dialog).getByRole("alert")).toContainText("다시 보내기 전에");
  const rows = await history(stack);
  expect(rows).toHaveLength(2);
  const sent = rows.find((row) => row.operation === "send")!;
  expect(sent).toMatchObject({ version: 2, delivery: "unconfirmed", state: "disconnected" });
  expect(peer.posts).toEqual([
    {
      message: { messageId: sent.id, role: "ROLE_USER", parts: [{ text }] },
      configuration: { returnImmediately: true },
    },
  ]);

  // The daemon must resolve the receipt from storage even after the original renderer is gone.
  await page.reload();
  const reopened = await open(page);
  await button(reopened, "모의 서버 열기").click();
  await button(reopened, "기록 열기 " + sent.id).click();
  await expect(receipt(reopened)).toContainText("메시지 전송 · 결과 확인 필요");
  await expect(button(reopened, "이어서 답하기")).toHaveCount(0);
  await expect(button(reopened, "한 번 전송")).toHaveCount(0);
  expect(await history(stack)).toEqual(rows);
  // The extra card read checks the exact capabilities at commit time.
  expect(peer.requests).toEqual([...reads, card, card, "POST /work/message:send"]);
});

test("AG-UI resumes an interrupt with only reviewed answers and can stop a live local stream", async ({
  page,
  stack,
  peer,
}) => {
  await stack.agentsPage(page);
  const dialog = await register(page, peer, "agUi");
  const text = "보고서를 정리해 주세요.";
  await preview(dialog, peer, text);
  expect(peer.requests).toEqual(["OPTIONS /work"]);
  await button(dialog, "한 번 전송").click();
  await expect(receipt(dialog)).toContainText("메시지 전송 · 입력 필요");
  await expect(result(dialog)).toContainText("입력을 기다립니다.");
  const first = peer.posts[0]!;
  expect(first).toEqual({
    protocolVersion: "1.0",
    threadId: expect.any(String),
    runId: expect.any(String),
    messages: [{ id: expect.any(String), role: "user", content: text }],
  });

  await button(dialog, "이어서 답하기").click();
  await expect(dialog).toContainText("어떤 형식으로 정리할까요?");
  await dialog.getByLabel("format 답변", { exact: true }).fill("표");
  await expect(button(dialog, "전송 내용 확인")).toBeDisabled();
  await dialog.getByRole("checkbox", { name: "caption 답변 취소" }).check();
  await button(dialog, "전송 내용 확인").click();
  await expect(dialog.getByText('"표"', { exact: true })).toBeVisible();
  await expect(dialog).toContainText("caption · 답변 취소");
  expect(peer.posts).toHaveLength(1);
  await button(dialog, "한 번 전송").click();
  await expect(receipt(dialog)).toContainText("이어서 답하기 · 완료");
  await expect(result(dialog)).toContainText("표로 정리했습니다.");
  const next = peer.posts[1]!;
  expect(next).toEqual({
    protocolVersion: "1.0",
    threadId: first.threadId,
    runId: expect.any(String),
    messages: [],
    resume: [
      { interruptId: "format", status: "resolved", payload: "표" },
      { interruptId: "caption", status: "cancelled" },
    ],
  });
  expect(next.runId).not.toBe(first.runId);
  const rows = await history(stack);
  expect(rows.find((row) => row.operation === "resume")).toMatchObject({
    id: next.runId,
    previous: first.runId,
    delivery: "observed",
  });

  // A local stop closes the owned SSE subscription. It sends no cancellation to the peer.
  peer.hold = true;
  await preview(dialog, peer, "두 번째 보고서");
  await button(dialog, "한 번 전송").click();
  await expect.poll(() => peer.stream).toBe("open");
  await button(dialog, "수신 중단").click();
  await button(dialog, "대상 확인").click();
  await expect(dialog).toContainText("서버에 취소를 보내지 않습니다.");
  expect(peer.stream).toBe("open");
  await button(dialog, "수신 중단 확정").click();
  await expect(receipt(dialog)).toContainText("메시지 전송 · 수신 중단");
  await expect.poll(() => peer.stream).toBe("closed");
  const stopped = await history(stack);
  expect(stopped).toHaveLength(3);
  expect(stopped.find((row) => row.id === peer.posts[2]!.runId)).toMatchObject({
    operation: "send",
    delivery: "stopped",
  });
  expect(peer.requests).toEqual(["OPTIONS /work", "POST /work", "POST /work", "POST /work"]);
});
