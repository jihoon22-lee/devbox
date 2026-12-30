import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { openFileLocation } from "../../../shell/fileLocation";
import { TooltipProvider } from "../../../ui";
import { PaneContext } from "../../../workbench/pane";
import { ProjectWire } from "../../projects/test-wire";
import { runFixture } from "../../runs/test-wire";
import { chatTask, task } from "../test-fixtures";
import { useDrafts } from "./drafts";
import { RunTab, useAgentRuns } from "./RunTab";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => <div>터미널</div> }));
vi.mock("../../runs/LogView", () => ({
  LogView: ({ sources, onOpenLocation }: { sources: unknown; onOpenLocation: (location: unknown) => void }) => (
    <div>
      실행 로그 {JSON.stringify(sources)}
      <button type="button" onClick={() => onOpenLocation({ path: "x.ts", line: 1 })}>
        위치 열기
      </button>
    </div>
  ),
}));
vi.mock("../../../shell/fileLocation", () => ({ openFileLocation: vi.fn().mockResolvedValue(undefined) }));
beforeEach(() => useAgentRuns.setState({ runs: {} }));
async function setup(state: ReturnType<typeof task>["state"] = "running") {
  const wire = new ProjectWire({ trustNotRequired: true });
  useAgentRuns.getState().set("a1", "run-1");
  const node = (state: ReturnType<typeof task>["state"]) => (
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <RunTab task={task("a1", state)} />
      </TooltipProvider>
    </RpcProvider>
  );
  const view = render(node(state));
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.config", { config: { agent: { test: "true" } }, error: null });
    wire.reply("runtime.get", {
      rev: "1",
      run: { ...runFixture, kind: "agentTest", state: "failed", exit: { code: 1 } },
    });
  });
  await screen.findByText(/종료 코드 1/);
  await screen.findByRole("button", { name: "위치 열기" });
  return { wire, view, node };
}
test("agent test displays runtime logs and its runtime result", async () => {
  await setup();
  expect(screen.getByText(/실행 로그/)).toBeVisible();
  expect(screen.getByText(/실행 ID run-1 · 종료 코드 1/)).toBeVisible();
});
test("of two clicked log locations only the last may open", async () => {
  await setup();
  const button = screen.getByRole("button", { name: "위치 열기" });
  fireEvent.click(button);
  fireEvent.click(button);
  const current = vi.mocked(openFileLocation).mock.calls.map((call) => call[3]?.());
  expect(current).toEqual([false, true]);
});
test("explicit failure button reads masked server logs and prevents duplicate clicks", async () => {
  const { wire } = await setup();
  const button = screen.getByRole("button", { name: "에이전트에게 실패 로그 보내기" });
  fireEvent.click(button);
  fireEvent.click(button);
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  expect(wire.request("logs.search").params).toMatchObject({
    sources: [{ kind: "run", runId: "run-1" }],
    query: "",
    limit: 200,
  });
  await act(async () =>
    wire.reply("logs.search", {
      items: [
        { src: { kind: "run", runId: "run-1" }, text: "masked [REDACTED]", ts: "2", stream: "stdout" },
        { src: { kind: "run", runId: "run-1" }, text: "older", ts: "1", stream: "stderr" },
      ],
      nextCursor: null,
    }),
  );
  await waitFor(() => expect(wire.requests("agents.send")).toHaveLength(1));
  expect(wire.request("agents.send").params).toMatchObject({
    id: "a1",
    text: expect.stringContaining("> older\n> masked [REDACTED]"),
  });
  fireEvent.click(button);
  expect(wire.requests("agents.send")).toHaveLength(1);
  await act(async () => wire.reply("agents.send", task("a1")));
  expect(await screen.findByText("실패 로그를 보냈습니다.")).toBeVisible();
  expect(button).toBeDisabled();
});
test("closing an agent during log read prevents send and removes actions", async () => {
  const { wire, view, node } = await setup();
  fireEvent.click(screen.getByRole("button", { name: "에이전트에게 실패 로그 보내기" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  view.rerender(node("closed"));
  await act(async () => wire.reply("logs.search", { items: [], nextCursor: null }));
  expect(wire.requests("agents.send")).toHaveLength(0);
  expect(screen.queryByRole("button", { name: "에이전트에게 실패 로그 보내기" })).toBeNull();
  expect(screen.queryByRole("button", { name: "테스트 다시 실행" })).toBeNull();
});
test("a cancelled log request shows the cancellation without an empty next action", async () => {
  const { wire } = await setup();
  fireEvent.click(screen.getByRole("button", { name: "에이전트에게 실패 로그 보내기" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("logs.search").id, error: { code: "cancelled" } }),
  );
  expect(await screen.findByRole("status")).toHaveTextContent(/^요청이 취소되었습니다\.$/);
});
test("failed send shows feedback; rerun returns a new runtime ID after a trust check", async () => {
  const { wire } = await setup();
  fireEvent.click(screen.getByRole("button", { name: "에이전트에게 실패 로그 보내기" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  await act(async () => wire.fail("logs.search"));
  expect(await screen.findByRole("status")).not.toHaveTextContent("보냈습니다");
  fireEvent.click(screen.getByRole("button", { name: "테스트 다시 실행" }));
  await waitFor(() => expect(wire.requests("agents.test")).toHaveLength(1));
  await act(async () => wire.reply("agents.test", { runId: "run-2" }));
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(2));
  expect(wire.request("runtime.get", -1).params).toEqual({ runId: "run-2" });
  expect(screen.getByText(/실행 로그/)).toHaveTextContent("run-2");
});
test("runtime.changed refreshes the selected result", async () => {
  const { wire } = await setup();
  const subscription = wire.sent.find(
    (message) => message.type === "subscribe" && message.topic === "runtime.changed",
  )!;
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: subscription.id,
      topic: "runtime.changed",
      rev: "2",
      payload: { rev: "2", projectId: "a" },
    }),
  );
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(2));
  await act(async () =>
    wire.reply("runtime.get", {
      rev: "2",
      run: { ...runFixture, kind: "agentTest", state: "exited", exit: { code: 0 } },
    }),
  );
  expect(await screen.findByText(/종료 코드 0/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "에이전트에게 실패 로그 보내기" })).toBeNull();
});

test("the failure log is held while the agent waits for a choice in its terminal", async () => {
  const { wire, view, node } = await setup("waiting");
  const button = screen.getByRole("button", { name: "에이전트에게 실패 로그 보내기" });
  expect(button).toBeDisabled();
  fireEvent.click(button);
  expect(wire.requests("logs.search")).toHaveLength(0);
  view.rerender(node("running"));
  expect(screen.getByRole("button", { name: "에이전트에게 실패 로그 보내기" })).toBeEnabled();
});

test("persisted agent test runs restore latest run and allow switching history", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <RunTab task={task("a1", "running")} />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(1));
  expect(wire.request("runtime.runs").params).toEqual({ projectId: "a", agentId: "a1", limit: 20 });
  await act(async () => {
    wire.reply("projects.config", { config: { agent: { test: "true" } }, error: null });
    wire.reply("runtime.runs", {
      rev: "1",
      items: [
        {
          ...runFixture,
          id: "run-2",
          kind: "agentTest",
          agentId: "a1",
          state: "exited",
          exit: { code: 0 },
          startedMs: 2000,
        },
        {
          ...runFixture,
          id: "run-1",
          kind: "agentTest",
          agentId: "a1",
          state: "failed",
          exit: { code: 1 },
          startedMs: 1000,
        },
      ],
    });
  });
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(1));
  expect(wire.request("runtime.get").params).toEqual({ runId: "run-2" });
  const select = await screen.findByLabelText("테스트 실행 기록");
  fireEvent.change(select, { target: { value: "run-1" } });
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(2));
  expect(wire.request("runtime.get", 1).params).toEqual({ runId: "run-1" });
});

test.each(["answered as unknown", "still on its way"] as const)(
  "a log %s cannot be sent again after a look at another tab",
  async (when) => {
    // What a pane keeps lives as long as the window: a pane of its own for each case.
    const pane = when === "still on its way" ? 8 : 7;
    const wire = new ProjectWire({ trustNotRequired: true });
    useAgentRuns.getState().set("a1", "run-1");
    // The connection stays over a change of tabs: only the screen goes.
    const tree = (shown: boolean) => (
      <PaneContext.Provider value={{ id: pane, active: true, holdsFocus: () => true }}>
        <RpcProvider client={wire.client}>
          <TooltipProvider>{shown && <RunTab task={task("a1", "running")} />}</TooltipProvider>
        </RpcProvider>
      </PaneContext.Provider>
    );
    // Each mount reads anew: the answers go to its own requests.
    const read = async (mount: number) => {
      await waitFor(() => expect(wire.requests("projects.config")).toHaveLength(mount));
      await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(mount));
      await act(async () => {
        wire.reply("projects.config", { config: { agent: { test: "true" } }, error: null });
        wire.reply("runtime.get", {
          rev: "1",
          run: { ...runFixture, kind: "agentTest", state: "failed", exit: { code: 1 } },
        });
      });
      return screen.findByRole("button", { name: "에이전트에게 실패 로그 보내기" });
    };
    const view = render(tree(true));
    fireEvent.click(await read(1));
    await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
    await act(async () =>
      wire.reply("logs.search", {
        items: [{ src: { kind: "run", runId: "run-1" }, text: "boom", ts: "1", stream: "stderr" }],
        nextCursor: null,
      }),
    );
    await waitFor(() => expect(wire.requests("agents.send")).toHaveLength(1));
    if (when === "answered as unknown") {
      await act(async () =>
        wire.deliver({
          type: "response",
          id: wire.request("agents.send").id,
          error: { code: "agents.delivery_unknown" },
        }),
      );
    }
    view.rerender(tree(false));
    view.rerender(tree(true));
    expect(await screen.findByRole("button", { name: "에이전트에게 실패 로그 보내기" })).toBeDisabled();
  },
);

test("a conversation puts the failure log into its draft once and sends nothing", async () => {
  const onInstruct = vi.fn();
  const wire = new ProjectWire({ trustNotRequired: true });
  useAgentRuns.getState().set("c", "run-1");
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        {/* Also while the conversation waits for an answer: nothing is typed into a terminal. */}
        <RunTab task={chatTask("c", "waiting")} onInstruct={onInstruct} />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.config", { config: { agent: { test: "true" } }, error: null });
    wire.reply("runtime.get", {
      rev: "1",
      run: { ...runFixture, kind: "agentTest", state: "failed", exit: { code: 1 } },
    });
  });
  const button = await screen.findByRole("button", { name: "실패 로그를 지시에 넣기" });
  expect(screen.queryByRole("button", { name: "에이전트에게 실패 로그 보내기" })).not.toBeInTheDocument();
  for (const times of [1, 2]) {
    fireEvent.click(button);
    await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(times));
    await act(async () =>
      wire.reply("logs.search", {
        items: [{ src: { kind: "run", runId: "run-1" }, text: "boom", ts: "1", stream: "stderr" }],
        nextCursor: null,
      }),
    );
    await waitFor(() => expect(onInstruct).toHaveBeenCalledTimes(times));
  }
  expect(useDrafts.getState().text.c?.split("> boom")).toHaveLength(2);
  expect(wire.requests("agents.send")).toHaveLength(0);
});
