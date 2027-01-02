import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import type { ChatConversation, ChatFailure, ChatPending, OpenFailure } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { openMain } from "../../../shell/openMain";
import { ProjectWire } from "../../projects/test-wire";
import type { AgentTask } from "../model";
import { chatTask, conversation } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { feedOf } from "./feed";
import { StatusLine } from "./StatusLine";
import { canStop, stopHere } from "./stop";
import { fakeClock } from "./test-layout";
import { rpcWrapper } from "./testing";
import { ToComposerContext } from "./toComposer";
import { useChatStatus } from "./useChatStatus";

vi.mock("../../../shell/openMain", () => ({ openMain: vi.fn() }));

beforeEach(() => useAgentsUi.setState({ creating: false, draft: undefined }));
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
});

async function mount(state: Partial<ChatConversation>, task: AgentTask = chatTask("c"), popout = false) {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, task.id);
  const put = (next: Partial<ChatConversation>) => act(() => feed.accept(conversation(task.id, next)));
  put(state);
  const toComposer = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <ToComposerContext value={toComposer}>
        <StatusLine task={task} feed={feed} popout={popout} />
      </ToComposerContext>
    </RpcProvider>,
  );
  await act(async () => {});
  expect(wire.client.state).toBe("ready");
  return Object.assign(wire, { show: put, toComposer });
}
const button = (name: string) => screen.queryByRole("button", { name });
const turn = { id: "t", by: "user" as const, startedMs: 0 };
const asked = (atMs: number) => [{ key: "model" as const, value: "m", state: "asked" as const, message: null, atMs }];
const open = (why: OpenFailure): ChatFailure => ({ type: "open", why });
const failed = (over: Partial<AgentTask> = {}): AgentTask => ({
  ...chatTask("c", "failed"),
  prompt: "고쳐 줘",
  ...over,
});

/** How far the daemon's clock is from the one of this window. */
const CLOCKS = { "the same": 0, "a minute behind": -60_000, "a minute ahead": 60_000 };
describe.each(Object.entries(CLOCKS))("the clock of the daemon is %s", (_, ahead) => {
  test.each<[string, number, (at: number) => Partial<ChatConversation>]>([
    ["stopping", 10_000, (at) => ({ stopping: at, turn })],
    ["sending without a turn", 30_000, (at) => ({ sending: at })],
    ["compacting without a turn", 30_000, (at) => ({ compacting: at })],
    ["a setting not answered", 30_000, (at) => ({ pending: asked(at) })],
  ])("[재연결] is offered once %s has taken too long", async (_name, limit, state) => {
    vi.useFakeTimers();
    const wire = await mount(state(Date.now() + ahead));
    act(() => void vi.advanceTimersByTime(limit - 1000));
    expect(button("재연결")).toBeNull();
    act(() => void vi.advanceTimersByTime(2000));
    expect(button("재연결")).toBeInTheDocument();
    await act(async () => fireEvent.click(button("재연결")!));
    expect(wire.request("agents.reopen", -1).params).toEqual({ id: "c", generation: 1 });
    expect(wire.requests("agents.submit")).toHaveLength(0);
  });
});

test("a tool that does not answer a stop is said to", async () => {
  vi.useFakeTimers();
  await mount({ stopping: Date.now(), turn });
  act(() => void vi.advanceTimersByTime(11_000));
  expect(screen.getByRole("status")).toHaveTextContent("도구가 중단에 답하지 않습니다.");
});

test("a look at another tab does not begin the count again", () => {
  vi.useFakeTimers();
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  act(() => feed.accept(conversation("c", { stopping: 1, turn })));
  const task = chatTask("c");
  const draw = () => renderHook(() => useChatStatus(feed, task), { wrapper: rpcWrapper(wire) });
  const before = draw();
  act(() => void vi.advanceTimersByTime(8_000));
  before.unmount();
  expect(draw().result.current.row).toBe(9);
  act(() => void vi.advanceTimersByTime(3_000));
  expect(draw().result.current.row).toBe(8);
});

test("a compaction inside a turn offers nothing", async () => {
  vi.useFakeTimers();
  await mount({ compacting: Date.now(), turn });
  act(() => void vi.advanceTimersByTime(31_000));
  expect(button("재연결")).toBeNull();
});

test("a conversation this version cannot operate, and a failed one without a reason, can be opened again", async () => {
  await mount({ process: "unknown" });
  expect(button("재연결")).toBeInTheDocument();
  cleanup();
  await mount({ process: "off" }, failed());
  expect(button("재연결")).toBeInTheDocument();
});

test("opening again asks first and reads the state again", async () => {
  const { later } = fakeClock();
  const wire = await mount({ process: "unknown" });
  fireEvent.click(button("재연결")!);
  await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.reopen", -1).id,
      error: { code: "agents.work_running", detail: { state: "s", turn: false, items: ["x"], total: 1, known: true } },
    }),
  );
  await later();
  fireEvent.click(await screen.findByRole("button", { name: "모두 끝내고 재연결" }));
  await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(2));
  expect(wire.request("agents.reopen", -1).params).toEqual({
    id: "c",
    generation: 1,
    stopRunning: true,
    confirmed: "s",
  });
  await act(async () => wire.reply("agents.reopen", chatTask("c")));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test("a reopen that asks about the folder names the task's work folder", async () => {
  const wire = await mount({ process: "unknown" });
  fireEvent.click(button("재연결")!);
  await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.reopen", -1).id,
      error: {
        code: "agents.folder_trust",
        detail: { folder: "/f", files: [".mcp.json"], more: 0, digest: "d", without: false, note: null },
      },
    }),
  );
  expect(screen.getByText("이 작업의 작업 폴더: /fixture/worktree")).toBeInTheDocument();
  wire.show({ head: 2, process: "unknown", needsNewTask: true });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(button("재연결")).toBeNull();
  expect(button("같은 지시로 새 작업")).toBeInTheDocument();
  expect(wire.requests("agents.reopen")).toHaveLength(1);
});

test("a refused reopen is said", async () => {
  const wire = await mount({ process: "unknown" });
  fireEvent.click(button("재연결")!);
  await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(1));
  await act(async () => wire.fail("agents.reopen"));
  expect(screen.getByRole("alert")).toBeInTheDocument();
});

test("a_conversation_that_is_gone_offers_a_new_start", async () => {
  const note =
    "[재연결]은 이 대화를 이어 엽니다. [터미널에서 새로 시작]은 같은 지시로 새 작업을 만들며 이 대화의 내용은 이어지지 않습니다.";
  const wire = await mount({ process: "off", failure: open({ type: "gone" }) }, failed());
  expect(button("재연결")).toBeInTheDocument();
  expect(screen.getByText(note)).toBeInTheDocument();
  fireEvent.click(button("터미널에서 새로 시작")!);
  expect(useAgentsUi.getState().creating).toBe(true);
  expect(useAgentsUi.getState().draft).toEqual({
    prompt: "고쳐 줘",
    profile: "claude",
    mode: "cli",
    kind: "directory",
    path: "/fixture/worktree",
  });
  expect(wire.requests("agents.start")).toHaveLength(0);

  cleanup();
  await mount({ process: "off", failure: open({ type: "gone" }) }, failed({ location: "project" }));
  fireEvent.click(button("터미널에서 새로 시작")!);
  expect(useAgentsUi.getState().draft).toEqual({
    prompt: "고쳐 줘",
    profile: "claude",
    mode: "cli",
    kind: "project",
    projectId: "a",
  });

  cleanup();
  await mount({ process: "off", failure: open({ type: "signIn" }) }, failed());
  expect(button("재연결")).toBeInTheDocument();
  expect(button("터미널에서 새로 시작")).toBeNull();
  expect(screen.queryByText(note)).toBeNull();

  cleanup();
  await mount({ process: "off", failure: open({ type: "gone" }) }, failed(), true);
  expect(button("재연결")).toBeInTheDocument();
  expect(button("터미널에서 새로 시작")).toBeNull();
  fireEvent.click(button("주 창에서 열기")!);
  expect(openMain).toHaveBeenCalledWith({ agent: "c" });
});

test("a conversation that never had a tool can only be started as a new task", async () => {
  await mount({ generation: 0, process: "off" }, failed());
  expect(button("재연결")).toBeNull();
  expect(button("터미널에서 새로 시작")).toBeNull();
  fireEvent.click(button("같은 지시로 새 작업")!);
  expect(useAgentsUi.getState().draft).toEqual({ prompt: "고쳐 줘", kind: "worktree", projectId: "a", mode: "chat" });

  cleanup();
  await mount({ generation: 0, process: "off" }, failed(), true);
  expect(button("같은 지시로 새 작업")).toBeNull();
  expect(button("주 창에서 열기")).toBeInTheDocument();
});

test("a resting conversation offers nothing", async () => {
  await mount({ process: "off" });
  expect(screen.queryByRole("button")).toBeNull();
});

test("a failed first launch keeps the reason and offers a fresh review without retrying", async () => {
  const failure = { type: "start", text: "승인한 작업 폴더가 바뀌었습니다." } as const;
  const wire = await mount({ process: "off", needsNewTask: true, failure }, failed());
  expect(screen.getByRole("status")).toHaveTextContent(failure.text);
  expect(screen.getByRole("status")).toHaveTextContent("작업 폴더와 설정을 다시 검토하고 승인하세요.");
  expect(screen.queryByText(/재연결/)).toBeNull();
  expect(button("터미널에서 새로 시작")).toBeNull();
  fireEvent.click(button("같은 지시로 새 작업")!);
  expect(useAgentsUi.getState().draft).toEqual({ prompt: "고쳐 줘", kind: "worktree", projectId: "a", mode: "chat" });
  expect(wire.requests("agents.reopen")).toHaveLength(0);
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test.each<[OpenFailure, string]>([
  [{ type: "gone" }, "새 작업은 주 창에서 시작합니다. [주 창에서 열기]를 누르세요."],
  [{ type: "notReopened" }, "새 작업은 주 창에서 시작합니다. [주 창에서 열기]를 누르세요."],
  [
    { type: "otherConversation" },
    "[재연결]을 누르세요. 다시 같으면 [주 창에서 열기]를 누르고 그 창에서 새로 시작하세요.",
  ],
  [{ type: "otherSettings" }, "모델이나 권한을 다시 고른 뒤 [재연결]을 누르세요."],
  [
    { type: "tooOld", version: "0.1" },
    "도구를 업데이트한 뒤 [재연결]을 누르거나, [주 창에서 열기]를 누르고 그 창에서 새로 시작하세요.",
  ],
])("a popout names only what it shows: $type", async (why, next) => {
  await mount({ process: "off", failure: open(why) }, failed(), true);
  expect(screen.getByRole("status")).toHaveTextContent(next);
});

test("a tool that opens nothing again is not asked to", async () => {
  await mount({ process: "off", failure: open({ type: "notReopened" }) }, failed());
  expect(said()).toBe(
    "이 도구는 지난 대화를 다시 여는 기능을 밝히지 않았습니다" +
      "[터미널에서 새로 시작]을 누르거나 [같은 지시로 새 작업]으로 다시 시작하세요.",
  );
  expect(button("재연결")).toBeNull();
  expect(button("터미널에서 새로 시작")).toBeInTheDocument();
  expect(document.body).not.toHaveTextContent("[재연결]");
});

test("a popout without any tool yet says where to start again", async () => {
  await mount({ generation: 0, process: "off" }, failed(), true);
  expect(screen.getByRole("status")).toHaveTextContent(
    "[주 창에서 열기]를 누르고 그 창에서 [같은 지시로 새 작업]을 누르세요.",
  );
});

test("a refusal is not shown for a later opening of the conversation", async () => {
  const wire = await mount({ process: "unknown" });
  fireEvent.click(button("재연결")!);
  await waitFor(() => expect(wire.requests("agents.reopen")).toHaveLength(1));
  await act(async () => wire.fail("agents.reopen"));
  expect(screen.getByRole("alert")).toBeInTheDocument();
  // Another window reopened it, and it cannot be operated again.
  wire.show({ process: "unknown", generation: 2 });
  expect(screen.queryByRole("alert")).toBeNull();
});

const said = () => screen.getByRole("status").textContent;
const refuse = (wire: ProjectWire, method: string, code: string) =>
  act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code } }));

test("an answer that waits for the user says so, and an opening conversation has no button", async () => {
  const wire = await mount({ turn, requests: [3] });
  expect(said()).toBe("답을 기다리는 중");
  expect(button("중단")).toBeEnabled();
  wire.show({ process: "starting" });
  expect(said()).toBe("대화를 여는 중…");
  expect(screen.queryByRole("button")).toBeNull();
});

test("a conversation of which nothing could be read can be read again", async () => {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  render(
    <RpcProvider client={wire.client}>
      <StatusLine task={chatTask("c")} feed={feed} />
    </RpcProvider>,
  );
  expect(said()).toBe("");
  act(() => void feed.retain());
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => {
    wire.fail("agents.conversation");
    wire.fail("agents.timeline");
  });
  expect(said()).toBe("대화의 상태를 읽지 못했습니다");
  fireEvent.click(button("다시 확인")!);
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(2));
});

test("a_stop_names_the_turn_on_screen", async () => {
  const wire = await mount({ turn });
  button("중단")!.focus();
  fireEvent.click(button("중단")!);
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  expect(wire.request("agents.interrupt").params).toEqual({
    id: "c",
    generation: 1,
    what: { type: "turn", turn: "t" },
  });
  // It keeps the focus while it waits.
  expect(button("중단하는 중…")).toHaveAttribute("aria-disabled", "true");
  expect(button("중단하는 중…")).toHaveFocus();
  await act(async () => wire.reply("agents.interrupt", {}));
  expect(wire.toComposer).not.toHaveBeenCalled();
  wire.show({ turn, stopping: Date.now(), interrupting: true });
  expect(said()).toBe("중단하는 중…");
  expect(screen.queryByRole("button")).toBeNull();
  expect(wire.toComposer).toHaveBeenCalledTimes(1);
  // Only an answer asked for the stop: the tool may go on, so it can be pressed.
  wire.show({ turn, stopping: Date.now() });
  expect(button("중단")).not.toHaveAttribute("aria-disabled");
  wire.show({});
  expect(screen.queryByRole("button")).toBeNull();
  // The focus was elsewhere.
  expect(wire.toComposer).toHaveBeenCalledTimes(1);
});

test("a stop that comes too late only says that the answer had ended", async () => {
  const wire = await mount({ turn });
  fireEvent.click(button("중단")!);
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  wire.show({});
  await refuse(wire, "agents.interrupt", "agents.turn_over");
  expect(screen.getByRole("alert").textContent).toBe("답변이 이미 끝났습니다");
  // Not said over a later answer, nor after it.
  wire.show({ turn: { ...turn, id: "t2" } });
  expect(screen.queryByRole("alert")).toBeNull();
  wire.show({});
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a second press of [중단] does nothing before the state tells of the first", async () => {
  const wire = await mount({ turn });
  // Held as by the tab, so that the state is read again.
  act(() => void feedOf(wire.client, "c").retain());
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => wire.reply("agents.conversation", conversation("c", { turn })));
  expect(canStop()).toBe(true);
  act(() => void stopHere());
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  // Also before the daemon has answered, and by the button.
  act(() => void stopHere());
  fireEvent.click(button("중단하는 중…")!);
  await act(async () => wire.reply("agents.interrupt", {}));
  // Nor before the state says that the turn is being stopped.
  act(() => void stopHere());
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(2));
  const stopping = conversation("c", { turn, stopping: Date.now(), interrupting: true });
  await act(async () => wire.reply("agents.conversation", stopping));
  expect(canStop()).toBe(false);
  expect(stopHere()).toBe(false);
  await act(async () => {});
  expect(wire.requests("agents.interrupt")).toHaveLength(1);
  cleanup();
  expect(canStop()).toBe(false);
});

const change = (over: Partial<ChatPending>): ChatPending => ({
  key: "effort",
  value: "high",
  state: "waiting",
  message: null,
  atMs: 1,
  ...over,
});

/** Sending waits until then. */
const CHOOSE = "보내려면 다른 값을 고르거나 [변경 취소]를 누르세요.";
test.each<[Partial<ChatPending>, string]>([
  [{ state: "refused", message: "not here" }, `추론을 높음으로 바꾸지 못했습니다: not here${CHOOSE}`],
  [{ state: "refused", key: "model", value: "gpt-6" }, `모델을 gpt-6으로 바꾸지 못했습니다${CHOOSE}`],
  [{ state: "refused", key: "permission", value: null }, `권한을 도구 설정대로 바꾸지 못했습니다${CHOOSE}`],
  [
    { state: "confirm", key: "permission" },
    "권한을 바꾸려면 도구를 다시 열어야 합니다. 실행 중인 작업이 있어 기다립니다.",
  ],
  [{}, "바꾼 설정을 확인하는 중…"],
  [{ state: "asked", atMs: Date.now() }, "바꾼 설정을 확인하는 중…"],
])("a changed setting %o is told", async (over, text) => {
  await mount({ pending: [change(over)] });
  expect(said()).toBe(text);
});

test("a setting that waits for the folder is told", async () => {
  await mount({ pending: [change({})], queue: { paused: "trust", direct: null, items: [] } });
  expect(said()).toBe("폴더의 도구 설정을 확인해야 바꾼 설정을 적용합니다.");
  cleanup();
  const paused = { paused: "trust" as const, direct: null, items: [] };
  await mount({ tool: "registered:goose", pending: [change({})], queue: paused });
  expect(said()).toBe("이 폴더에서 이 도구를 쓸지 확인해야 바꾼 설정을 적용합니다.");
});

test("a setting that was not taken is given up from the line", async () => {
  const wire = await mount({ settingsVersion: 4, pending: [change({ state: "refused" })] });
  expect(button("확인하고 바꾸기")).toBeNull();
  fireEvent.click(button("변경 취소")!);
  await waitFor(() => expect(wire.requests("agents.configure")).toHaveLength(1));
  expect(wire.request("agents.configure").params).toEqual({
    id: "c",
    generation: 1,
    version: 4,
    change: { type: "cancel", key: "effort" },
  });
  await act(async () => wire.reply("agents.configure", conversation("c", { settingsVersion: 5 })));
  expect(said()).toBe("");
  expect(screen.queryByRole("button")).toBeNull();
});

test("a setting that ends running work is asked about first", async () => {
  const { later } = fakeClock();
  const pending = [change({ state: "confirm" })];
  const wire = await mount({ settingsVersion: 4, pending });
  expect(button("변경 취소")).toBeInTheDocument();
  fireEvent.click(button("확인하고 바꾸기")!);
  await waitFor(() => expect(wire.requests("agents.configure")).toHaveLength(1));
  const first = wire.request("agents.configure").params;
  expect(first).toEqual({
    id: "c",
    generation: 1,
    version: 4,
    change: { type: "set", key: "effort", value: "high" },
  });
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.configure", -1).id,
      error: { code: "agents.work_running", detail: { state: "s", turn: false, items: ["x"], total: 1, known: true } },
    }),
  );
  await later();
  fireEvent.click(await screen.findByRole("button", { name: "모두 끝내고 적용" }));
  await waitFor(() => expect(wire.requests("agents.configure")).toHaveLength(2));
  expect(wire.request("agents.configure", -1).params).toEqual({ ...first!, stopRunning: true, confirmed: "s" });
  await refuse(wire, "agents.configure", "agents.settings_changed");
  expect(screen.queryByRole("dialog")).toBeNull();
  // The head of the conversation says why (`ChatHeader.test.tsx`).
  expect(screen.queryByRole("alert")).toBeNull();
  expect(button("변경 취소")).not.toHaveAttribute("aria-disabled");
});

/** What the daemon says to a permission that allows more, or that it cannot compare. */
const widens = (wire: ProjectWire) => refuse(wire, "agents.configure", "agents.setting_widens");

test("a permission that waits is asked about again before it is sent", async () => {
  const pending = [change({ state: "confirm", key: "permission", value: "all" })];
  const permissions = [
    { value: "ask", label: "실행 전에 묻기", note: "" },
    { value: "all", label: "모두 허용", note: "묻지 않고 씁니다" },
  ];
  const state = { settingsVersion: 4, pending, permissions, chosen: { permission: "all" } };
  const wire = await mount({ ...state, reported: { permission: { value: "ask", detail: "" } } });
  fireEvent.click(button("확인하고 바꾸기")!);
  await waitFor(() => expect(wire.requests("agents.configure")).toHaveLength(1));
  // It may have been widened in another window.
  expect(wire.request("agents.configure").params).toEqual({
    id: "c",
    generation: 1,
    version: 4,
    change: { type: "set", key: "permission", value: "all" },
  });
  await widens(wire);
  const asked = screen.getByRole("dialog", { name: "권한을 넓힐까요?" });
  expect(asked).toHaveTextContent("지금: 실행 전에 묻기 바꾼 뒤: 모두 허용 묻지 않고 씁니다");
  fireEvent.click(button("취소")!);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  // The daemon asks about that too where the tool may allow less by now.
  fireEvent.click(button("변경 취소")!);
  await waitFor(() => expect(wire.requests("agents.configure")).toHaveLength(2));
  await widens(wire);
  expect(screen.getByRole("dialog", { name: "권한을 넓힐까요?" })).toHaveTextContent("바꾼 뒤: 바꾸기 전의 권한");
});

test("an instruction that waits behind a changed setting is explained", async () => {
  const queue = {
    paused: null,
    direct: "i",
    items: [
      {
        id: "i",
        content: { type: "text" as const, text: "글" },
        state: "queued" as const,
        reason: null,
        version: 1,
        atMs: 1,
      },
    ],
  };
  const wire = await mount({ queue, pending: [change({ state: "waiting" })] }, chatTask("c", "running"));
  expect(said()).toBe("바꾼 설정을 확인하는 중…");
  wire.show({ queue: { ...queue, paused: "setting" }, pending: [change({ state: "refused" })] });
  expect(said()).toBe(`추론을 높음으로 바꾸지 못했습니다${CHOOSE}`);
  expect(button("변경 취소")).toBeInTheDocument();
});

test("[중단] does not wait for a setting that is on its way", async () => {
  const wire = await mount({ pending: [change({ state: "confirm" })] });
  fireEvent.click(button("변경 취소")!);
  await waitFor(() => expect(wire.requests("agents.configure")).toHaveLength(1));
  wire.show({ turn });
  expect(button("중단")).not.toHaveAttribute("aria-disabled");
  fireEvent.click(button("중단")!);
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
});

test("without a connection every button is locked", async () => {
  const wire = await mount({ turn });
  await act(async () => wire.close());
  expect(button("중단")).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(button("중단")!);
  await act(async () => wire.connect());
  await waitFor(() => expect(button("중단")).not.toHaveAttribute("aria-disabled"));
  expect(wire.requests("agents.interrupt")).toHaveLength(0);
});

test("a second draws nothing again until it changes what can be done", async () => {
  vi.useFakeTimers();
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  act(() => feed.accept(conversation("c", { sending: Date.now() })));
  const drawn = vi.fn();
  const task = chatTask("c");
  renderHook(
    () => {
      const status = useChatStatus(feed, task);
      drawn(status);
      return status;
    },
    { wrapper: rpcWrapper(wire) },
  );
  await act(async () => {});
  drawn.mockClear();
  act(() => void vi.advanceTimersByTime(29_000));
  // Read again, with nothing in it that matters here.
  act(() => feed.accept(conversation("c", { sending: Date.now() - 29_000, head: 2 })));
  expect(drawn).not.toHaveBeenCalled();
  act(() => void vi.advanceTimersByTime(2_000));
  expect(drawn).toHaveBeenCalledTimes(1);
  expect(drawn).toHaveBeenCalledWith(expect.objectContaining({ row: 14, actions: ["reopen"] }));
});

test("stop warns only while this tool also ends running subagents", async () => {
  const features = { ...conversation("c", {}).features, stopsSubagents: true };
  const work = [{ id: "a", command: "research", process: false, subagent: true }];
  const wire = await mount({ turn, features, work });
  expect(button("중단")).toHaveAttribute(
    "title",
    "답변을 중단하면 도구가 따로 실행 중인 에이전트도 끝납니다. 따로 실행 중인 명령은 계속됩니다.",
  );
  wire.show({ turn, work });
  expect(button("중단")).not.toHaveAttribute("title");
  wire.show({ turn, features, work: [{ id: "c", command: "sleep", process: true }] });
  expect(button("중단")).not.toHaveAttribute("title");
  wire.show({ turn, features, work: [] });
  expect(button("중단")).not.toHaveAttribute("title");
});
