import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type {
  ChatConversation,
  ChatQueue,
  ChatTimeline,
  PauseReason,
  QueuedInstruction,
  TimelineItem,
} from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { draftOf, useDrafts, useSending } from "../detail/drafts";
import type { AgentTask } from "../model";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { contentOf } from "./content";
import { feedOf } from "./feed";
import { QueueList } from "./QueueList";
import { forgetCheck } from "./recordCheck";
import { forgetWindow } from "./submission";
import { mountTab } from "./test-tab";
import { fakeClock } from "./test-layout";
import { sizedList } from "./testing";
import { ToComposerContext } from "./toComposer";
import { toolText } from "./toolText";

vi.mock("./toolText", async (load) => {
  const real = await load<typeof import("./toolText")>();
  return { ...real, toolText: vi.fn(real.toolText) };
});
const { toolText: realText } = await vi.importActual<typeof import("./toolText")>("./toolText");

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  vi.mocked(toolText).mockImplementation(realText);
  useSending.setState({ keys: {} });
  forgetCheck("c");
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
  expect(names("q의 글")).toEqual(["고치기", "지우기"]);
  expect(names("s의 글")).toEqual([]);
  expect(item("s의 글").getByText("보내는 중")).toBeInTheDocument();
  expect(names("u의 글")).toEqual(["전달됨으로 표시", "초안으로 되돌리기", "도구 기록에서 확인"]);
  expect(item("u의 글").getByText("전달 확인 안 됨. 저절로 다시 보내지 않습니다.")).toBeInTheDocument();
  expect(names("r의 글")).toEqual(["전송 예약", "고치기", "초안으로 되돌리기", "지우기"]);
  expect(item("r의 글").getByText("도구가 거절했습니다: 너무 깁니다")).toBeInTheDocument();
  expect(item("/review src").getByText("명령")).toBeInTheDocument();
  // The one that waits for the user is first.
  const order = screen.getAllByRole("listitem").map((each) => each.dataset.instruction);
  expect(order).toEqual(["u", "q", "s", "r", "m"]);
  expect(item("q의 글").getByRole("button", { name: "지우기" })).toHaveAccessibleDescription("q의 글");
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
  const { later } = fakeClock();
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
  await later();
  fireEvent.click(screen.getByRole("button", { name: "이 폴더의 설정을 쓰고 계속" }));
  await waitFor(() => expect(chat.wire.requests("agents.queue")).toHaveLength(2));
  expect(chat.wire.request("agents.queue", -1).params).toEqual({
    id: "c",
    generation: 1,
    change: { type: "resume" },
    trust: { digest: "d", answer: "use" },
  });
});

const queueRef = () => screen.getByRole("region", { name: "예약 목록" });

test("the head counts what is reserved, and stops it or goes on", async () => {
  const items = [row("a"), row("b"), row("d"), row("u", { state: "unknown" })];
  const chat = await list({ ...queue(items), direct: "d" });
  expect(within(queueRef()).getByText("전송 예약 2개")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "계속" })).not.toBeInTheDocument();
  press("예약 멈추기");
  await chat.asked({ type: "pause" });
  // The daemon sends the first one at that moment: it goes, and the rest stays.
  await act(async () => chat.wire.reply("agents.queue", queue([row("b")], "user")));
  chat.show(queue([row("a", { state: "sending" }), row("b")], "user"));
  expect(within(queueRef()).getByText("전송 예약 1개")).toBeInTheDocument();
  expect(names("a의 글")).toEqual([]);
  expect(names("b의 글")).toEqual(["고치기", "지우기"]);
  expect(screen.queryByRole("button", { name: "예약 멈추기" })).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "계속" })).toBeInTheDocument();
});

test("with nothing reserved there is nothing to stop", async () => {
  await list({ ...queue([row("d")]), direct: "d" });
  expect(screen.queryByRole("button", { name: "예약 멈추기" })).not.toBeInTheDocument();
});

test("the instruction that goes first says so, and what it waits for", async () => {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  const state = { queue: { ...queue([row("d"), row("a")], "user"), direct: "d" } };
  act(() => feed.accept(conversation("c", state)));
  render(
    <RpcProvider client={wire.client}>
      <QueueList task={chatTask("c")} feed={feed} />
    </RpcProvider>,
  );
  expect(item("d의 글").getByText("먼저 보냄")).toBeInTheDocument();
  expect(item("a의 글").queryByText("먼저 보냄")).not.toBeInTheDocument();
  const pending = [{ key: "model" as const, value: "m", state: "asked" as const, message: null, atMs: Date.now() }];
  act(() => feed.accept(conversation("c", { ...state, pending })));
  expect(item("d의 글").getByText("설정이 걸리면 보냄")).toBeInTheDocument();
});

test("a press that is too late for [지우기] says so under the list", async () => {
  const chat = await list(queue([row("a"), row("b")]));
  press("지우기", "a의 글");
  await chat.asked({ type: "remove", instruction: "a", version: 3 });
  expect(item("a의 글").getByRole("button", { name: "지우는 중…" })).toBeInTheDocument();
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.queue", -1).id,
      error: { code: "agents.instruction_changed" },
    }),
  );
  chat.show(queue([row("a", { state: "sending", version: 4 }), row("b")]));
  expect(item("a의 글").getByText("보내는 중")).toBeInTheDocument();
  expect(names("a의 글")).toEqual([]);
  expect(within(queueRef()).getByRole("alert")).toHaveTextContent("이미 바뀌었거나 보낸 지시입니다");
});

test("a_refused_steer_can_be_queued", async () => {
  const content = { type: "command", name: "review", args: "src" } as const;
  const chat = await list(queue([row("r", { state: "refused", reason: "지금은 안 됩니다", content })], "returned"));
  press("전송 예약", "/review src");
  await chat.asked({ type: "edit", instruction: "r", version: 3, content });
});

test("a conversation that cannot be opened again lets every instruction be copied", async () => {
  const writeText = vi.fn(async () => {});
  vi.stubGlobal("navigator", Object.assign(Object.create(navigator), { clipboard: { writeText } }));
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  const items = [row("a"), row("u", { state: "unknown", content: { type: "command", name: "review", args: "x" } })];
  act(() => feed.accept(conversation("c", { generation: 0, process: "off", queue: queue(items) })));
  render(
    <RpcProvider client={wire.client}>
      <QueueList task={chatTask("c", "failed")} feed={feed} />
    </RpcProvider>,
  );
  expect(names("a의 글")).toContain("복사");
  expect(names("/review x")).not.toContain("도구 기록에서 확인");
  await act(async () => press("복사", "/review x"));
  expect(writeText).toHaveBeenCalledWith("/review x");
  vi.unstubAllGlobals();
});

test("a long instruction shows its start, and all of it on a press", async () => {
  const long = `${"가".repeat(700)} 끝`;
  await list(queue([row("a", { content: { type: "text", text: long } }), row("b")]));
  expect(screen.queryByText(long)).not.toBeInTheDocument();
  expect(names("b의 글")).not.toContain("모두 보기");
  fireEvent.click(screen.getByRole("button", { name: "모두 보기" }));
  expect(screen.getByText(long)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "모두 보기" })).not.toBeInTheDocument();
});

test("the focus of a deleted instruction goes to the next one, and from the last one to the composer", async () => {
  const toComposer = vi.fn();
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  const put = (items: QueuedInstruction[]) =>
    act(async () => feed.accept(conversation("c", { queue: queue(items, items.length ? "user" : null) })));
  await put([row("a"), row("b"), row("e")]);
  render(
    <RpcProvider client={wire.client}>
      <button type="button">다른 곳</button>
      <ToComposerContext.Provider value={toComposer}>
        <QueueList task={chatTask("c")} feed={feed} />
      </ToComposerContext.Provider>
    </RpcProvider>,
  );
  const line = (text: string) => screen.getByText(text).closest("li")!;
  item("b의 글").getByRole("button", { name: "지우기" }).focus();
  await put([row("a"), row("e")]);
  expect(line("e의 글")).toHaveFocus();
  // A button that goes away while its row stays leaves the focus on the row.
  item("e의 글").getByRole("button", { name: "고치기" }).focus();
  await put([row("a"), row("e", { state: "sending" })]);
  expect(line("e의 글")).toHaveFocus();
  screen.getByRole("button", { name: "다른 곳" }).focus();
  await put([row("e")]);
  expect(screen.getByRole("button", { name: "다른 곳" })).toHaveFocus();
  expect(toComposer).not.toHaveBeenCalled();
  item("e의 글").getByRole("button", { name: "지우기" }).focus();
  await put([]);
  expect(toComposer).toHaveBeenCalledTimes(1);
});

const checks = "도구 기록에서 확인";
const LOOKING = "도구의 기록을 확인하는 중…";
const NOT_FOUND = "도구의 기록에서 찾지 못했습니다. 대화와 작업 폴더를 보고 직접 정하세요.";

test.each<[string, Partial<ChatConversation>, boolean]>([
  ["at rest", {}, true],
  ["turned off", { process: "off" }, true],
  ["answering", { turn: { id: "t", by: "user", startedMs: 1 } }, false],
])("the record can be looked at when the tool rests: %s", async (_name, state, can) => {
  const wire = await mountTab({ ...state, queue: queue([row("u", { state: "unknown" })], "unknown") });
  const button = item("u의 글").getByRole("button", { name: checks });
  expect(button).toHaveAttribute(
    "title",
    can
      ? "도구를 다시 열어 그 기록에 이 지시가 있는지 봅니다. 지시는 보내지 않습니다."
      : "답변이 끝난 뒤 확인할 수 있습니다",
  );
  fireEvent.click(button);
  await act(async () => {});
  expect(wire.requests("agents.reopen")).toHaveLength(can ? 1 : 0);
});

/** The tab with an instruction that is not confirmed, and the tool opened again to look for it. */
async function checking() {
  const unknown = queue([row("u", { state: "unknown" }), row("v", { state: "unknown" })], "unknown");
  const wire = await mountTab({ queue: unknown });
  fireEvent.click(item("u의 글").getByRole("button", { name: checks }));
  await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(1));
  expect(wire.request("agents.reopen").params).toEqual({ id: "c", generation: 1 });
  await act(async () => wire.reply("agents.reopen", chatTask("c")));
  expect(item("u의 글").getByText(LOOKING)).toBeInTheDocument();
  expect(item("v의 글").queryByText(LOOKING)).not.toBeInTheDocument();
  press("전달됨으로 표시", "u의 글");
  await wire.become({ generation: 2, process: "starting", queue: unknown });
  expect(item("u의 글").getByText(LOOKING)).toBeInTheDocument();
  const gone = () => wire.become({ generation: 2, queue: queue([row("v", { state: "unknown" })], "unknown") });
  const read = (items: TimelineItem[]) =>
    act(async () => wire.reply("agents.timeline", { items, change: 9, more: false }));
  return { wire, unknown, gone, read };
}

describe("checking_ends_with_an_answer", () => {
  afterEach(() => vi.useRealTimers());
  const sentNothing = (wire: ProjectWire) => {
    expect(wire.requests("agents.submit")).toEqual([]);
    expect(wire.requests("agents.queue")).toEqual([]);
  };

  test.each([
    ["sent", "도구의 기록에 있어 대화에 넣었습니다."],
    ["notSent", "다른 창에서 이 지시를 초안으로 되돌렸습니다."],
  ])("it left the list, %s", async (what, words) => {
    const { wire, gone, read } = await checking();
    await gone();
    expect(screen.queryByText(words)).not.toBeInTheDocument();
    await read(what === "sent" ? [user(2, "u")] : []);
    if (what === "notSent") {
      // That read was on its way before the row left: only the next one tells.
      expect(screen.queryByText(words)).not.toBeInTheDocument();
      await read([]);
    }
    const line = await screen.findByText(words);
    expect(line.closest('[role="status"]')).toBeInTheDocument();
    // Until the user does the next thing.
    fireEvent.keyDown(document.body, { key: "a" });
    expect(screen.queryByText(words)).not.toBeInTheDocument();
    sentNothing(wire);
  });

  test("it left the list, and nobody can tell where to", async () => {
    const { wire, unknown } = await checking();
    // The rows are read anew, after more changes than are read one by one.
    vi.spyOn(feedOf(wire.client, "c"), "gone").mockReturnValue("unsure");
    await wire.become({ generation: 2, queue: queue(unknown.items.slice(1), "unknown") });
    expect(await screen.findByText("이 지시가 목록에 없습니다. 대화에서 확인하세요.")).toBeInTheDocument();
    sentNothing(wire);
  });

  test("it is still there five seconds after the tool is open", async () => {
    const { wire, unknown } = await checking();
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
    await wire.become({ generation: 2, queue: unknown });
    await act(async () => vi.advanceTimersByTime(4000));
    expect(item("u의 글").getByText(LOOKING)).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTime(1500));
    expect(item("u의 글").getByText(NOT_FOUND)).toBeInTheDocument();
    expect(item("v의 글").queryByText(NOT_FOUND)).not.toBeInTheDocument();
    sentNothing(wire);
    press("전달됨으로 표시", "u의 글");
    await waitFor(() => expect(wire.requests("agents.queue")).toHaveLength(1));
  });

  test.each([{ type: "start", text: "x" } as const, null])("the tool goes off again: %o", async (failure) => {
    const { wire, unknown } = await checking();
    await wire.become({ generation: 2, process: "off", queue: unknown, failure });
    // Not that it was not found: the record was not read.
    expect(item("u의 글").getByRole("status").textContent).toBe("기록을 확인하지 못했습니다. 다시 확인하세요.");
    sentNothing(wire);
    press("전달됨으로 표시", "u의 글");
    await waitFor(() => expect(wire.requests("agents.queue")).toHaveLength(1));
  });

  test("the user cancels, or it is refused", async () => {
    const wire = await mountTab({ queue: queue([row("u", { state: "unknown" })], "unknown") });
    const refuse = (code: string, detail?: unknown) =>
      act(async () =>
        wire.deliver({ type: "response", id: wire.request("agents.reopen", -1).id, error: { code, detail } }),
      );
    fireEvent.click(item("u의 글").getByRole("button", { name: checks }));
    await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(1));
    const detail = { state: "s", turn: false, items: ["sleep 300"], total: 1, known: true };
    await refuse("agents.work_running", detail);
    expect(screen.getByRole("button", { name: "모두 끝내고 재연결" })).toBeInTheDocument();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "취소" })));
    expect(screen.queryByText(LOOKING)).not.toBeInTheDocument();
    await act(async () => {});
    fireEvent.click(item("u의 글").getByRole("button", { name: checks }));
    await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(2));
    await refuse("agents.chat_open");
    expect(within(queueRef()).getByRole("alert")).toHaveTextContent("이미 연결된 대화입니다");
    expect(screen.queryByText(LOOKING)).not.toBeInTheDocument();
  });
});

test.each([
  [{ history: false }, ""],
  [
    { history: false, resend: "이미 대화에 들어갔을 수 있습니다. 다시 보내면 두 번 전해질 수 있습니다." },
    " 이미 대화에 들어갔을 수 있습니다. 다시 보내면 두 번 전해질 수 있습니다.",
  ],
])("a tool whose record has no numbers says so instead: %o", async (own, more) => {
  vi.mocked(toolText).mockImplementation((tool) => ({ ...realText(tool), ...own }));
  await list(queue([row("u", { state: "unknown" })], "unknown"));
  expect(names("u의 글")).toEqual(["전달됨으로 표시", "초안으로 되돌리기"]);
  expect(
    item("u의 글").getByText(`이 도구의 기록으로는 확인할 수 없습니다. 대화와 작업 폴더를 보고 정하세요.${more}`),
  ).toBeInTheDocument();
});

test("a returned command goes back into the draft as one", async () => {
  const content = { type: "command", name: "review", args: "src" } as const;
  const chat = await list(queue([row("u", { state: "unknown", content })], "unknown"));
  press("초안으로 되돌리기");
  await chat.asked({ type: "settle", instruction: "u", delivered: false });
  await act(async () => chat.wire.reply("agents.queue", queue([])));
  await waitFor(() => expect(contentOf(draftOf("c"))).toEqual(content));
});
