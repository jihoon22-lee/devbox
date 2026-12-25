import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import type { TimelineItem } from "../../../rpc/gen/rpc";
import { METHOD_INFO } from "../../../rpc/gen/rpc";
import type { ProjectWire } from "../../projects/test-wire";
import type { AgentTask } from "../model";
import { chatTask, task } from "../test-fixtures";
import { feedOf } from "./feed";
import { mountTab, said } from "./test-tab";
import { answerRows, frames, openRow, requestRow, sentRow, sizedList, timelinePage } from "./testing";
import { forgetJump, jumpTo } from "./useJumpTo";

const MISSING = "터미널에서 이어서 한 부분은 이 기록에 없습니다.";
let list: ReturnType<typeof sizedList>;
beforeEach(() => {
  forgetJump();
  localStorage.clear();
  list = sizedList({ width: 800, height: 400, row: 40 });
});
afterEach(cleanup);

const first: TimelineItem = { ...sentRow(1, "i1"), body: { kind: "user", text: "처음" } };
const closed = chatTask("c", "closed");
/** It was a conversation and goes on in a terminal. */
const moved = (state: AgentTask["state"] = "running"): AgentTask => ({ ...task("c", state), wasChat: true });
/** What was asked of the daemon and changes something. */
const changes = (wire: ProjectWire) =>
  wire.sent.filter(({ method }) => method && METHOD_INFO[method as keyof typeof METHOD_INFO].kind === "mutation");
const past = () => screen.queryByRole("group", { name: "지난 대화" });

test.each([
  ["closed", closed],
  ["moved to a terminal", moved()],
  ["moved and closed", moved("closed")],
])("a_past_conversation_has_no_way_to_send: %s", async (_, each) => {
  const rows = [first, requestRow(2), openRow(3, "답하는 중", 1), sentRow(4, "i2")];
  const wire = await mountTab(
    {
      requests: [2],
      turn: { id: "t", by: "user", startedMs: 1 },
      queue: {
        paused: "user",
        direct: null,
        items: [{ id: "i3", text: "예약한 지시", state: "queued" } as never],
      },
      failure: { type: "lost" },
      process: "unknown",
    },
    each,
    timelinePage(rows, 1),
  );
  await list.resized();
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.queryByRole("region", { name: "예약 목록" })).toBeNull();
  expect(screen.queryByText("예약한 지시")).toBeNull();
  const names = screen.queryAllByRole("button").map((button) => button.textContent || button.ariaLabel || "");
  expect(names.filter((name) => /보내|예약|허용|거절|중단|재연결|계속|지시|실행$/.test(name))).toEqual([]);
  const log = screen.getByRole("log", { name: "대화" });
  log.focus();
  for (const key of [{ key: "Enter", code: "Enter", ctrlKey: true }, { key: "Enter" }, { key: "Escape" }, { key: "a" }])
    fireEvent.keyDown(document.activeElement!, key);
  await act(async () => {});
  expect(changes(wire)).toEqual([]);
  expect(document.activeElement).toBe(log);
  expect(said()).toEqual([]);
});

test("a_moved_task_says_what_is_missing", async () => {
  const wire = await mountTab({}, moved(), timelinePage([first], 1));
  expect(screen.getByText(MISSING)).toBeInTheDocument();
  // It still runs in its terminal: nothing was closed.
  expect(past()).toBeNull();
  cleanup();
  await mountTab({}, moved("closed"), timelinePage([first], 1));
  expect(screen.getByText(MISSING)).toBeInTheDocument();
  expect(past()).toHaveTextContent("에 끝낸 대화입니다. 읽기만 할 수 있습니다.");
  cleanup();
  await mountTab({}, closed, timelinePage([first], 1));
  expect(screen.queryByText(MISSING)).toBeNull();
  expect(past()).toBeInTheDocument();
  cleanup();
  await mountTab({}, chatTask("c"), timelinePage([first], 1));
  expect(past()).toBeNull();
  expect(changes(wire)).toEqual([]);
});

test("a_found_line_opens_its_row", async () => {
  // 10,000 rows, of which the last ones are read first.
  const wire = await mountTab({}, closed, timelinePage(answerRows(9_951, 10_000), 1, true), false, "r10000");
  await list.resized();
  const show = vi.spyOn(feedOf(wire.client, "c"), "show");
  const asked = wire.requests("agents.timeline").length;
  // Another conversation's row is none of this one's.
  act(() => jumpTo("d", 7));
  await act(async () => {});
  expect(show).not.toHaveBeenCalled();
  act(() => jumpTo("c", 5_001));
  await waitFor(() => expect(show).toHaveBeenCalledExactlyOnceWith(5_001));
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(asked + 1));
  // Not the 5,000 rows in between.
  const { before } = wire.request("agents.timeline", -1).params as { before: number };
  expect(before).toBeGreaterThan(5_001);
  expect(before).toBeLessThan(5_300);
  await act(async () => wire.reply("agents.timeline", timelinePage(answerRows(before - 100, before - 1), 1, true)));
  await list.resized();
  await frames(8);
  await list.resized();
  expect(await screen.findByText("r5001")).toBeInTheDocument();
  // Gone to once: the reader may go on from there.
  act(() => jumpTo("d", 7));
  await frames(2);
  expect(show).toHaveBeenCalledOnce();
});

test("a row that is meant before the conversation is open is gone to once its list is there", async () => {
  jumpTo("c", 3);
  const wire = await mountTab({}, closed, timelinePage([first, ...answerRows(2, 60)], 1), false, "r3");
  await list.resized();
  await frames(8);
  await list.resized();
  expect(screen.getByRole("log", { name: "대화" }).dataset.following).toBe("false");
  // Nothing came since the reader is here: all of it was there.
  expect(screen.getByRole("button", { name: "맨 아래로" })).toBeInTheDocument();
  const show = vi.spyOn(feedOf(wire.client, "c"), "show");
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await frames(3);
  expect(show).not.toHaveBeenCalled();
});

test("an imported conversation whose tool tells nothing says how it goes on", async () => {
  const imported = { ...closed, imported: true };
  await mountTab({}, imported, timelinePage([first], 1));
  expect(screen.queryByText(/지난 내용을 알려 주지 않습니다/)).toBeNull();
  cleanup();
  const words = "Claude Code는 지난 내용을 알려 주지 않습니다. 이어서 하면 도구는 앞의 대화를 기억한 채 답합니다.";
  await mountTab({}, imported, timelinePage([], 1), false, words);
  cleanup();
  await mountTab({}, closed, timelinePage([], 1), false, "아직 주고받은 내용이 없습니다");
  cleanup();
  // It goes on in a terminal: nobody can carry it on.
  await mountTab({}, { ...moved(), imported: true }, timelinePage([], 1), false, "아직 주고받은 내용이 없습니다");
});
