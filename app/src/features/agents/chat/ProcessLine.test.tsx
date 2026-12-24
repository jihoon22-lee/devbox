import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ChatConversation, ChatFailure, OpenFailure } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { openMain } from "../../../shell/openMain";
import { ProjectWire } from "../../projects/test-wire";
import type { AgentTask } from "../model";
import { chatTask, conversation } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { feedOf } from "./feed";
import { ProcessLine } from "./ProcessLine";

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
  render(
    <RpcProvider client={wire.client}>
      <ProcessLine task={task} feed={feed} popout={popout} />
    </RpcProvider>,
  );
  await act(async () => {});
  expect(wire.client.state).toBe("ready");
  return Object.assign(wire, { show: put });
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

test.each<[string, number, () => Partial<ChatConversation>]>([
  ["stopping", 10_000, () => ({ stopping: Date.now(), turn })],
  ["sending without a turn", 30_000, () => ({ sending: Date.now() })],
  ["compacting without a turn", 30_000, () => ({ compacting: Date.now() })],
  ["a setting not answered", 30_000, () => ({ pending: asked(Date.now()) })],
])("[재연결] is offered once %s has taken too long", async (_name, limit, state) => {
  vi.useFakeTimers();
  const wire = await mount(state());
  act(() => void vi.advanceTimersByTime(limit - 1000));
  expect(button("재연결")).toBeNull();
  act(() => void vi.advanceTimersByTime(2000));
  expect(button("재연결")).toBeInTheDocument();
  await act(async () => fireEvent.click(button("재연결")!));
  expect(wire.request("agents.reopen", -1).params).toEqual({ id: "c", generation: 1 });
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test("a tool that does not answer a stop is said to", async () => {
  await mount({ stopping: Date.now() - 11_000, turn });
  expect(screen.getByRole("status")).toHaveTextContent("도구가 중단에 답하지 않습니다.");
});

test("a compaction inside a turn offers nothing", async () => {
  await mount({ compacting: Date.now() - 31_000, turn: { ...turn, startedMs: Date.now() - 31_000 } });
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

test.each<[OpenFailure, string]>([
  [{ type: "gone" }, "새 작업은 주 창에서 시작합니다. [주 창에서 열기]를 누르세요."],
  [
    { type: "otherConversation" },
    "[재연결]을 누르세요. 다시 같으면 [주 창에서 열기]를 누르고 그 창에서 새로 시작하세요.",
  ],
  [{ type: "otherSettings" }, "[주 창에서 열기]를 누르고 그 창에서 새로 시작하세요."],
  [
    { type: "tooOld", version: "0.1" },
    "도구를 업데이트한 뒤 [재연결]을 누르거나, [주 창에서 열기]를 누르고 그 창에서 새로 시작하세요.",
  ],
])("a popout names only what it shows: $type", async (why, next) => {
  await mount({ process: "off", failure: open(why) }, failed(), true);
  expect(screen.getByRole("status")).toHaveTextContent(next);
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
