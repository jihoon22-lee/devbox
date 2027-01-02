import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { positionOf } from "../agents/chat/rowPlace";
import { answerRow, conversation, mountList, row, sizedList, timelinePage } from "../agents/chat/testing";
import { downloadTextResult } from "../tools/transforms/frame/ToolActions";

vi.mock("../tools/transforms/frame/ToolActions", async (original) => ({
  ...(await original<typeof import("../tools/transforms/frame/ToolActions")>()),
  downloadTextResult: vi.fn(),
}));

const source = { turn: "turn-a" };
const local = { threadId: "local-thread", runId: "local-run" };
const frames = [
  { type: "RUN_STARTED", ...local, protocolVersion: "1.0" },
  { type: "TEXT_MESSAGE_START", messageId: "m1", role: "user" },
  { type: "TEXT_MESSAGE_CONTENT", messageId: "m1", delta: "가려진 질문" },
  { type: "TEXT_MESSAGE_END", messageId: "m1" },
  { type: "TOOL_CALL_START", toolCallId: "c", toolCallName: "명령" },
  { type: "TOOL_CALL_ARGS", toolCallId: "c", delta: "{}" },
  { type: "TOOL_CALL_END", toolCallId: "c" },
  { type: "TOOL_CALL_RESULT", toolCallId: "c", messageId: "r", role: "tool", content: "완료" },
  { type: "TEXT_MESSAGE_START", messageId: "m2", role: "assistant" },
  { type: "TEXT_MESSAGE_CONTENT", messageId: "m2", delta: "<img src='https://invalid.test'>" },
  { type: "TEXT_MESSAGE_END", messageId: "m2" },
  { type: "RUN_FINISHED", ...local, outcome: { type: "success" } },
];
const result = { ...local, events: frames.map((event) => JSON.stringify(event)) };
function fresh(changes: Record<number, object> = {}) {
  const ids = { threadId: "next-thread", runId: "next-run" };
  const events = frames.map((frame, index) =>
    JSON.stringify({
      ...frame,
      ...(index === 0 || index === frames.length - 1 ? ids : {}),
      ...changes[index],
    }),
  );
  return { ...ids, events };
}

const method = "connections.replay";
const replay = () => screen.queryAllByRole("button", { name: "AG-UI 재생" });
const setup = async () => {
  const chat = await mountList(
    timelinePage(
      [
        row(1, { kind: "user", text: "private source user" }, source),
        answerRow(2, source),
        answerRow(3, { turn: "live", open: true }),
        answerRow(4),
      ],
      1,
    ),
  );
  await chat.state(conversation({ generation: 7 }));
  expect(replay()).toHaveLength(2);
  expect(chat.wire.requests(method)).toHaveLength(0);
  return chat;
};

async function open(position: number) {
  const chat = await setup();
  fireEvent.click(replay()[position - 1]!);
  const dialog = within(await screen.findByRole("dialog", { name: "AG-UI 재생" }));
  await waitFor(() => expect(chat.wire.requests(method)).toHaveLength(1));
  expect(chat.wire.request(method).params).toEqual({ id: "a", generation: 7, turn: "turn-a", position });
  return { chat, dialog };
}

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  vi.mocked(downloadTextResult).mockReset();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  localStorage.clear();
});

test("plays only an explicitly requested local turn and saves the masked event array on demand", async () => {
  const { chat, dialog } = await open(1);
  await act(async () => chat.wire.reply(method, result));
  const next = dialog.getByRole("button", { name: "다음 단계" });
  expect(dialog.getByText("가려진 질문")).toBeVisible();
  expect(dialog.queryByText(/private source user/)).toBeNull();
  expect(dialog.getByRole("button", { name: "이전 단계" })).toBeDisabled();
  fireEvent.click(next);
  expect(dialog.getByText("명령")).toBeVisible();
  fireEvent.click(next);
  expect(dialog.getByText("완료")).toBeVisible();
  fireEvent.click(next);
  expect(next).toBeDisabled();
  expect(dialog.getByText("<img src='https://invalid.test'>")).toBeVisible();
  expect(document.querySelector("[data-dialog-content] img")).toBeNull();
  expect(downloadTextResult).not.toHaveBeenCalled();
  fireEvent.click(dialog.getByRole("button", { name: "JSON 내보내기" }));
  expect(chat.wire.requests(method)).toHaveLength(2);
  expect(chat.wire.request(method, 1).params).toEqual(chat.wire.request(method).params);
  expect(downloadTextResult).not.toHaveBeenCalled();
  await act(async () => chat.wire.reply(method, fresh()));
  expect(downloadTextResult).toHaveBeenCalledTimes(1);
  const [text, name] = vi.mocked(downloadTextResult).mock.calls[0]!;
  expect(name).toMatch(/\.json$/);
  expect(JSON.parse(text)).toEqual(frames);
  expect(text).not.toContain("private source");
  expect(chat.wire.requests("connections.send")).toHaveLength(0);
  expect(chat.wire.requests("agents.instruct")).toHaveLength(0);
});

test("pauses on command or seek and stops the timer when the dialog closes", async () => {
  const { chat, dialog } = await open(2);
  await act(async () => chat.wire.reply(method, result));
  const cursor = dialog.getByRole("slider", { name: "재생 위치" });
  vi.useFakeTimers();
  fireEvent.click(dialog.getByRole("button", { name: "재생" }));
  act(() => vi.advanceTimersByTime(1600));
  expect(cursor).toHaveValue("2");
  fireEvent.click(dialog.getByRole("button", { name: "일시정지" }));
  act(() => vi.advanceTimersByTime(4000));
  expect(cursor).toHaveValue("2");
  fireEvent.click(dialog.getByRole("button", { name: "재생" }));
  fireEvent.change(cursor, { target: { value: "3" } });
  act(() => vi.advanceTimersByTime(4000));
  expect(cursor).toHaveValue("3");
  fireEvent.click(dialog.getByRole("button", { name: "재생" }));
  fireEvent.click(dialog.getByRole("button", { name: "닫기" }));
  act(() => vi.advanceTimersByTime(4000));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(chat.wire.requests(method)).toHaveLength(1);
});

test("withdraws replay on a replacement even if the old query answers later", async () => {
  const { chat, dialog } = await open(2);
  await chat.push(answerRow(2, { turn: "replacement" }));
  await act(async () => chat.wire.reply(method, result));
  expect(dialog.queryByRole("button", { name: "JSON 내보내기" })).toBeNull();
  expect(dialog.queryByText("가려진 질문")).toBeNull();
  expect(dialog.getByRole("alert")).toHaveTextContent(/바뀌었/);
});

test("a malformed or incomplete result never becomes an exportable turn", async () => {
  const { chat, dialog } = await open(2);
  await act(async () => chat.wire.reply(method, { ...result, events: result.events.slice(0, -1) }));
  expect(dialog.getByRole("alert")).toHaveTextContent(/기록/);
  expect(dialog.queryByRole("button", { name: "JSON 내보내기" })).toBeNull();
});

test("a closed row in an active turn is not a replayable result", async () => {
  const chat = await mountList(timelinePage([answerRow(1, source)], 1));
  await chat.state(conversation({ turn: { id: source.turn, by: "user", startedMs: 1 } }));
  expect(replay()).toHaveLength(0);
});

test("replay shares the copy controls outside selectable text without adding a line to each message", async () => {
  await setup();
  for (const action of replay()) {
    const article = action.closest<HTMLElement>("article[data-row]")!;
    const copy = within(article).getByRole("button", { name: "복사" });
    const controls = copy.parentElement!;
    expect(controls).toContainElement(action);
    expect(controls.closest("[data-row-text]")).toBeNull();
    expect(action.closest("[data-row-text]")).toBeNull();
    if (article.dataset.row === "2") {
      expect(within(controls).getByRole("button", { name: "참고 자료에 담기" })).toBeEnabled();
      expect(within(controls).getByRole("button", { name: "노트로 보내기" })).toBeEnabled();
    }
  }
});

test("the replay action retains the keyboard row without adding its text to copied content", async () => {
  await setup();
  const action = replay()[1]!;
  act(() => action.focus());
  expect(positionOf(document.activeElement)).toBe(2);
  expect(action.closest("article[data-row]")).toHaveAttribute("data-row", "2");
  expect(action.closest("[data-row-text]")).toBeNull();
});

test("a corrected answer or new mask forces a new review even when the selected instruction is unchanged", async () => {
  const { chat, dialog } = await open(1);
  await act(async () => chat.wire.reply(method, result));
  await chat.push(row(2, { kind: "answer", text: "보정된 답변", questions: [] }, source));
  const save = () => dialog.getByRole("button", { name: "JSON 내보내기" });
  fireEvent.click(save());
  expect(save()).toBeDisabled();
  fireEvent.click(save());
  expect(chat.wire.requests(method)).toHaveLength(2);
  const corrected = fresh({ 9: { delta: "보정된 답변" } });
  await act(async () => chat.wire.reply(method, corrected));
  expect(downloadTextResult).not.toHaveBeenCalled();
  expect(dialog.getByRole("alert")).toHaveTextContent(/바뀌/);
  fireEvent.change(dialog.getByRole("slider", { name: "재생 위치" }), { target: { value: "4" } });
  expect(dialog.getByText("보정된 답변")).toBeVisible();
  fireEvent.click(save());
  const masked = fresh({ 2: { delta: "[가림]" }, 9: { delta: "보정된 답변" } });
  await act(async () => chat.wire.reply(method, masked));
  expect(downloadTextResult).not.toHaveBeenCalled();
  expect(dialog.getByText("[가림]")).toBeVisible();
  fireEvent.click(save());
  await act(async () => chat.wire.reply(method, masked));
  expect(downloadTextResult).toHaveBeenCalledTimes(1);
  const [saved] = vi.mocked(downloadTextResult).mock.calls[0]!;
  expect(saved).not.toContain("가려진 질문");
  expect(saved).toContain("[가림]");
});

test("an unavailable turn withdraws the old preview before it can be saved", async () => {
  const { chat, dialog } = await open(2);
  await act(async () => chat.wire.reply(method, result));
  fireEvent.click(dialog.getByRole("button", { name: "JSON 내보내기" }));
  await act(async () => chat.wire.fail(method));
  expect(dialog.getByRole("alert")).toHaveTextContent(/기록/);
  expect(dialog.queryByRole("button", { name: "JSON 내보내기" })).toBeNull();
  expect(downloadTextResult).not.toHaveBeenCalled();
});

test("closing while verifying the export cancels any later save", async () => {
  const { chat, dialog } = await open(2);
  await act(async () => chat.wire.reply(method, result));
  fireEvent.click(dialog.getByRole("button", { name: "JSON 내보내기" }));
  fireEvent.click(dialog.getByRole("button", { name: "닫기" }));
  await act(async () => chat.wire.reply(method, fresh()));
  expect(downloadTextResult).not.toHaveBeenCalled();
});

test("the export comparison ignores only the two synthetic IDs on boundary frames", async () => {
  const { chat, dialog } = await open(2);
  await act(async () => chat.wire.reply(method, result));
  for (const changed of [
    fresh({ 0: { metadata: { version: "new" } } }),
    fresh({ 0: { metadata: { version: "new" } }, 2: { runId: "different" } }),
  ]) {
    fireEvent.click(dialog.getByRole("button", { name: "JSON 내보내기" }));
    await act(async () => chat.wire.reply(method, changed));
    expect(downloadTextResult).not.toHaveBeenCalled();
    expect(dialog.getByRole("alert")).toHaveTextContent(/바뀌/);
  }
});
