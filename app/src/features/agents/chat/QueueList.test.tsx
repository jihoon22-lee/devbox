import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatQueue, ChatTimeline, PauseReason, QueuedInstruction, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts, useSending } from "../detail/drafts";
import type { AgentTask } from "../model";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";
import { QueueList } from "./QueueList";
import { forgetWindow } from "./submission";
import { sizedList } from "./testing";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, revisions: {} });
  useSending.setState({ keys: {} });
});
afterEach(cleanup);

const row = (id: string, over: Partial<QueuedInstruction> = {}): QueuedInstruction => ({
  id,
  content: { type: "text", text: `${id}의 글` },
  state: "queued",
  reason: null,
  version: 3,
  atMs: 1,
  ...over,
});
const queue = (items: QueuedInstruction[], paused: PauseReason | null = null): ChatQueue => ({
  paused,
  direct: null,
  items,
});

async function list(state: ChatQueue, task: AgentTask = chatTask("c")) {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  const put = (next: ChatQueue) => act(() => feed.accept(conversation("c", { queue: next })));
  put(state);
  const view = render(
    <RpcProvider client={wire.client}>
      <QueueList task={task} feed={feed} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const asked = async (change: unknown, count = 1) => {
    await waitFor(() => expect(wire.requests("agents.queue")).toHaveLength(count));
    expect(wire.request("agents.queue", -1).params).toEqual({ id: "c", generation: 1, change });
  };
  return { wire, view, asked, show: put };
}
const item = (text: string) => within(screen.getByText(text).closest("li")!);
const names = (text: string) =>
  item(text)
    .queryAllByRole("button")
    .map((button) => button.textContent);
const press = (name: string, text?: string) =>
  fireEvent.click((text ? item(text) : screen).getByRole("button", { name }));

test("each unfinished instruction says where it is and what can be done", async () => {
  const chat = await list(
    queue([
      row("q"),
      row("s", { state: "sending" }),
      row("u", { state: "unknown" }),
      row("r", { state: "refused", reason: "너무 깁니다" }),
      row("m", { content: { type: "command", name: "review", args: "src" } }),
    ]),
  );
  expect(names("q의 글")).toEqual(["지우기"]);
  expect(names("s의 글")).toEqual([]);
  expect(item("s의 글").getByText("보내는 중")).toBeInTheDocument();
  expect(names("u의 글")).toEqual(["전달됨으로 표시", "초안으로 되돌리기"]);
  expect(item("u의 글").getByText("전달 확인 안 됨")).toBeInTheDocument();
  expect(names("r의 글")).toEqual(["초안으로 되돌리기", "지우기"]);
  expect(item("r의 글").getByText("도구가 거절했습니다: 너무 깁니다")).toBeInTheDocument();
  expect(screen.getByText("/review src")).toBeInTheDocument();
  press("지우기", "q의 글");
  await chat.asked({ type: "remove", instruction: "q", version: 3 });
  await act(async () => chat.wire.reply("agents.queue", queue([])));
  await waitFor(() => expect(item("u의 글").getByRole("button", { name: "전달됨으로 표시" })).toBeEnabled());
  press("전달됨으로 표시", "u의 글");
  await chat.asked({ type: "settle", instruction: "u", delivered: true }, 2);
});

test.each<[PauseReason, string, boolean]>([
  ["user", "예약을 멈췄습니다", true],
  ["interrupted", "중단해서 예약을 멈췄습니다", true],
  ["failed", "답변이 실패해 예약을 멈췄습니다", true],
  ["restarted", "Devbox가 다시 시작되어 예약을 멈췄습니다", true],
  ["ended", "도구가 종료되어 예약을 멈췄습니다", true],
  ["replaced", "새 대화로 바뀌어 예약을 멈췄습니다", true],
  ["returned", "보내지 못한 지시가 있어 예약을 멈췄습니다", true],
  ["unknown", "전달을 확인하지 못한 지시가 있어 예약을 멈췄습니다", false],
  ["trust", "폴더의 도구 설정을 확인해야 이어 갑니다", true],
  ["setting", "바꾼 설정이 적용되지 않아 예약을 멈췄습니다", false],
])("stopped by %s, also with nothing waiting", async (reason, text, resumes) => {
  const chat = await list(queue([], reason));
  expect(screen.getByText(text)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "계속" }) !== null).toBe(resumes);
  if (!resumes) return;
  press("계속");
  await chat.asked({ type: "resume" });
});

test("a failed task has nothing to resume, and a queue at rest shows nothing", async () => {
  await list(queue([], "ended"), chatTask("c", "failed"));
  expect(screen.queryByRole("button", { name: "계속" })).not.toBeInTheDocument();
  cleanup();
  const chat = await list(queue([]));
  expect(chat.view.container).toBeEmptyDOMElement();
});

test("a taken back text goes to the end of the draft, after a longer one that holds it", async () => {
  useDrafts.getState().set("c", "계속해서 고쳐 줘");
  const chat = await list(queue([row("r", { state: "refused", content: { type: "text", text: "계속" } })]));
  press("초안으로 되돌리기");
  await chat.asked({ type: "remove", instruction: "r", version: 3 });
  expect(useDrafts.getState().text.c).toBe("계속해서 고쳐 줘");
  await act(async () => chat.wire.reply("agents.queue", queue([])));
  await waitFor(() => expect(useDrafts.getState().text.c).toBe("계속해서 고쳐 줘\n\n계속"));
});

test("a refused taking back leaves the draft as it was", async () => {
  useDrafts.getState().set("c", "초안");
  const chat = await list(queue([row("u", { state: "unknown" })]));
  press("초안으로 되돌리기");
  await chat.asked({ type: "settle", instruction: "u", delivered: false });
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.queue", -1).id,
      error: { code: "agents.instruction_changed" },
    }),
  );
  expect(screen.getByRole("alert")).toHaveTextContent("이미 바뀌었거나 보낸 지시입니다 예약 목록을 확인하세요.");
  // Also when the row leaves the list later: nothing is remembered of it.
  chat.show(queue([]));
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(screen.queryByRole("button", { name: "초안으로 옮기기" })).not.toBeInTheDocument();
});

const user = (position: number, instruction: string): TimelineItem => ({
  position,
  atMs: position,
  turn: null,
  open: false,
  body: { kind: "user", text: "보낸 지시", instruction },
  part: 0,
  shown: null,
});
const page = (items: TimelineItem[], change: number): ChatTimeline => ({ items, change, more: false });
const LOST = "이 지시가 목록에 없습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";

/** The tab, with an instruction that waits to be delivered or not, taken back with the answer lost. */
async function lost() {
  let wire = new ProjectWire();
  const tab = () => (
    <RpcProvider client={wire.client}>
      <ChatTab task={chatTask("c")} />
    </RpcProvider>
  );
  const reads = () => wire.requests("agents.timeline");
  const open = async (items: QueuedInstruction[]) => {
    const states = wire.requests("agents.conversation").length;
    const pages = reads().length;
    const view = render(tab());
    await waitFor(() => expect(reads()).toHaveLength(pages + 1));
    await act(async () => wire.reply("agents.timeline", page([user(1, "earlier")], 1)));
    await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(states));
    await act(async () => {
      wire.reply("agents.profiles", { items: profiles });
      wire.reply("agents.conversation", conversation("c", { queue: queue(items) }));
    });
    return view;
  };
  useDrafts.getState().set("c", "초안");
  const view = await open([row("u", { state: "unknown" })]);
  fireEvent.click(await screen.findByRole("button", { name: "초안으로 되돌리기" }));
  await waitFor(() => expect(wire.requests("agents.queue")).toHaveLength(1));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  return {
    wire,
    view,
    open,
    /** Another window: it shares the storage and holds nothing of the conversation. */
    anew() {
      wire = new ProjectWire();
    },
    /** The list read again, without the row, then the read of changes that was started for it. */
    async dropped() {
      await waitFor(() => expect(reads()).toHaveLength(2));
      await act(async () => wire.reply("agents.timeline", page([], 1)));
      const states = wire.requests("agents.conversation");
      await waitFor(() => expect(states.length).toBeGreaterThan(1));
      await act(async () => wire.reply("agents.conversation", conversation("c", { queue: queue([]) })));
      await waitFor(() => expect(reads()).toHaveLength(3));
    },
    read: (items: TimelineItem[]) => act(async () => wire.reply("agents.timeline", page(items, 2))),
  };
}

test("a_returned_text_survives_a_lost_answer", async () => {
  const chat = await lost();
  await chat.dropped();
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  await chat.read([]);
  await waitFor(() => expect(useDrafts.getState().text.c).toBe("초안\n\nu의 글"));
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test("a returned text that turns out to have been delivered stays out of the draft", async () => {
  const chat = await lost();
  await chat.dropped();
  await chat.read([user(2, "u")]);
  expect(useDrafts.getState().text.c).toBe("초안");
  expect(screen.queryByText("u의 글")).not.toBeInTheDocument();
});

test.each(["초안으로 옮기기", "닫기"])("a window drawn anew only offers the returned text: %s", async (name) => {
  const chat = await lost();
  chat.view.unmount();
  chat.anew();
  await chat.open([]);
  await screen.findByText(LOST);
  expect(screen.getByText("u의 글")).toBeInTheDocument();
  expect(useDrafts.getState().text.c).toBe("초안");
  fireEvent.click(screen.getByRole("button", { name }));
  expect(screen.queryByText(LOST)).not.toBeInTheDocument();
  expect(useDrafts.getState().text.c).toBe(name === "닫기" ? "초안" : "초안\n\nu의 글");
});

test("a window that did not ask only offers a returned text", async () => {
  const chat = await lost();
  // The same storage, seen by a window that pressed nothing.
  forgetWindow();
  await chat.dropped();
  await chat.read([]);
  await screen.findByText(LOST);
  expect(useDrafts.getState().text.c).toBe("초안");
  fireEvent.click(screen.getByRole("button", { name: "초안으로 옮기기" }));
  expect(useDrafts.getState().text.c).toBe("초안\n\nu의 글");
});

test("a second press that is too late does not lose the text of the first", async () => {
  const chat = await lost();
  // Another tab and back, and pressed before the list is read again.
  chat.view.unmount();
  await chat.open([row("u", { state: "unknown" })]);
  fireEvent.click(await screen.findByRole("button", { name: "초안으로 되돌리기" }));
  await waitFor(() => expect(chat.wire.requests("agents.queue")).toHaveLength(2));
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.queue", -1).id,
      error: { code: "agents.instruction_changed" },
    }),
  );
  const sub = chat.wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
  const states = chat.wire.requests("agents.conversation").length;
  const pages = chat.wire.requests("agents.timeline").length;
  const payload = { id: "c", change: 1, head: 2, live: [] };
  await act(async () => chat.wire.deliver({ type: "event", subId: sub.id, rev: "20", payload }));
  await waitFor(() => expect(chat.wire.requests("agents.conversation").length).toBeGreaterThan(states));
  await act(async () => chat.wire.reply("agents.conversation", conversation("c", { queue: queue([]) })));
  await waitFor(() => expect(chat.wire.requests("agents.timeline").length).toBeGreaterThan(pages));
  await chat.read([]);
  await waitFor(() => expect(useDrafts.getState().text.c).toBe("초안\n\nu의 글"));
});

test("a queue stopped for the folder's files asks before it goes on", async () => {
  const chat = await list(queue([row("q")], "trust"));
  press("계속");
  await chat.asked({ type: "resume" });
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.queue", -1).id,
      error: {
        code: "agents.folder_trust",
        detail: { folder: "/f", files: [".mcp.json"], more: 0, digest: "d", without: true, note: null },
      },
    }),
  );
  expect(screen.getByText("이 작업의 작업 폴더: /fixture/worktree")).toBeInTheDocument();
  // The question stays also if the list goes away meanwhile.
  chat.show(queue([]));
  fireEvent.click(screen.getByRole("button", { name: "이 폴더의 설정을 쓰고 계속" }));
  await waitFor(() => expect(chat.wire.requests("agents.queue")).toHaveLength(2));
  expect(chat.wire.request("agents.queue", -1).params).toEqual({
    id: "c",
    generation: 1,
    change: { type: "resume" },
    trust: { digest: "d", answer: "use" },
  });
});
