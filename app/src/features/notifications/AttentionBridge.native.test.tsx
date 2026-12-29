import { act, cleanup, render, waitFor } from "@testing-library/react";
import { RpcProvider, useRpcSession } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { Area } from "../../workbench/Area";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { fakeKinds } from "../../workbench/test-kinds";
import { AgentDataProvider } from "../agents/AgentData";
import { profiles, task } from "../agents/test-fixtures";
import { ProjectDataProvider } from "../projects/ProjectData";
import { ProjectWire, projects } from "../projects/test-wire";
import { AttentionBridge } from "./AttentionBridge";
import { useNotifications } from "./store";

const mocks = vi.hoisted(() => ({ attention: vi.fn(), badge: vi.fn() }));
vi.mock("./native", () => ({ nativeAttention: mocks.attention, nativeBadge: mocks.badge }));
afterEach(() => {
  cleanup();
  useNotifications.getState().clear();
  vi.restoreAllMocks();
});
test("a task in a pane of the active tab is not announced by Windows, a hidden tab's or a hidden window's is", async () => {
  mocks.attention.mockReset();
  mocks.badge.mockReset();
  resetWorkbench();
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  const wire = new ProjectWire();
  const tree = (body: boolean) => (
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <TooltipProvider>
          {/* The body is drawn only for a section that has moved to it. */}
          {body && <Area kinds={fakeKinds} />}
          <AttentionBridge />
        </TooltipProvider>
      </AgentDataProvider>
    </RpcProvider>
  );
  const view = render(tree(true));
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => wire.reply("agents.list", { rev: "1", items: [task("a", "waiting"), task("b", "closed")] }));
  await waitFor(() => expect(mocks.badge).toHaveBeenCalledWith(1, 1));
  const sub = wire.sent.find((message) => message.topic === "agents.attention")!;
  let revision = 1;
  const visible = async (id = "a") => {
    await act(async () =>
      wire.deliver({
        type: "event",
        subId: sub.id,
        rev: String(++revision),
        payload: { id, state: "waiting", message: "입력 확인" },
      }),
    );
    return mocks.attention.mock.lastCall?.[0].visible;
  };
  expect(await visible()).toBe(false);
  expect(mocks.attention).toHaveBeenLastCalledWith({
    id: "a",
    title: "작업 a · 입력 대기",
    body: "claude — 입력 확인",
    visible: false,
  });
  // Beside the pane with the focus.
  act(() => void openTarget({ kind: "agent", id: "a" }));
  act(() => void openTarget({ kind: "run", id: "r" }, { place: "right" }));
  expect(await visible()).toBe(true);
  expect(await visible("missing")).toBe(false);
  // Another tab in front, and then only the task's shell.
  act(() => void openTarget({ kind: "run", id: "other" }));
  expect(await visible()).toBe(false);
  act(() => void openTarget({ kind: "terminal", id: "t" }));
  expect(await visible()).toBe(false);
  act(() => void openTarget({ kind: "agent", id: "a" }));
  expect(await visible()).toBe(true);
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  expect(await visible()).toBe(false);
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  // A section without the body.
  view.rerender(tree(false));
  expect(await visible()).toBe(false);
  expect(mocks.attention).toHaveBeenCalledTimes(8);
  expect(wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(1);
});
test.each([false, true])(
  "startup and unmount badge zeros never become a proven empty task snapshot (start on ready %s)",
  async (startOnReady) => {
    mocks.badge.mockReset();
    const { useNativeRuntime } = await import("../../shell/nativeRuntime");
    useNativeRuntime.setState({ openTasks: null, snapshotCurrent: false });
    const wire = new ProjectWire();
    const view = render(
      <RpcProvider client={wire.client}>
        <AgentDataProvider startOnReady={startOnReady}>
          <AttentionBridge />
        </AgentDataProvider>
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
    expect(mocks.badge.mock.calls).toEqual([[0, 0]]);
    expect(useNativeRuntime.getState().openTasks).toBeNull();
    expect(useNativeRuntime.getState().snapshotCurrent).toBe(false);
    await act(async () => wire.reply("agents.list", { rev: "1", items: [task("retained", "running")] }));
    await waitFor(() => expect(useNativeRuntime.getState().openTasks).toBe(1));
    expect(useNativeRuntime.getState().snapshotCurrent).toBe(true);
    expect(mocks.badge).toHaveBeenLastCalledWith(0, 1);
    view.unmount();
    expect(mocks.badge).toHaveBeenLastCalledWith(0, 0);
    expect(useNativeRuntime.getState().openTasks).toBe(1);
    expect(useNativeRuntime.getState().snapshotCurrent).toBe(false);
  },
);
test("run failure deduplicates the event before both native toast and notification center", async () => {
  mocks.attention.mockReset();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const sub = wire.sent.find((message) => message.topic === "notify.raised");
  const emit = async (id: string, rev: string) =>
    act(async () =>
      wire.deliver({
        type: "event",
        subId: sub?.id ?? "absent-run-subscription",
        rev,
        payload: { id, projectId: "프로젝트/한글", runId: "run-1", task: "검사/test", reason: "startLimit" },
      }),
    );
  await emit("event-1", "1");
  await emit("event-1", "2");
  expect(useNotifications.getState().items.filter((item) => item.target?.search?.runId === "run-1")).toHaveLength(1);
  expect(mocks.attention).toHaveBeenCalledTimes(1);
  expect(mocks.attention.mock.lastCall?.[0]).toMatchObject({
    id: "event-1",
    target: { to: "/runs", search: { projectId: "프로젝트/한글", runId: "run-1", task: "검사/test" } },
  });
  await emit("event-2", "3");
  expect(mocks.attention).toHaveBeenCalledTimes(2);
  expect(useNotifications.getState().items).toHaveLength(2);
  act(() => useNotifications.getState().clear());
  await emit("event-2", "4");
  expect(mocks.attention).toHaveBeenCalledTimes(2);
  expect(useNotifications.getState().items).toHaveLength(0);
});
test("a run that ended while the window is hidden is still announced", async () => {
  mocks.attention.mockReset();
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.sent.some((message) => message.topic === "notify.raised")).toBe(true));
  const sub = wire.sent.find((message) => message.topic === "notify.raised")!;
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: sub.id,
      rev: "1",
      payload: { id: "event-1", projectId: "p", runId: "run-1", task: "build", reason: "startLimit" },
    }),
  );
  expect(mocks.attention).toHaveBeenCalledTimes(1);
  expect(useNotifications.getState().items).toHaveLength(1);
});
test.each([
  ["startLimit", "서비스 재시작 한도 초과"],
  ["folderChanged", "폴더가 없거나 바뀌어 서비스를 시작하지 않음"],
])("a notice of a personal run (%s) says whose it is, to Windows as well", async (reason, title) => {
  mocks.attention.mockReset();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const sub = wire.sent.find((message) => message.topic === "notify.raised")!;
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: sub.id,
      rev: "1",
      payload: { id: "personal-1", projectId: null, runId: "run-1", task: "backup", reason },
    }),
  );
  const target = { to: "/runs", search: { owner: "personal", runId: "run-1", task: "backup" } };
  expect(useNotifications.getState().items).toMatchObject([{ id: "personal-1", title, body: "backup", target }]);
  expect(mocks.attention).toHaveBeenCalledExactlyOnceWith({
    id: "personal-1",
    title,
    body: "backup",
    visible: false,
    target,
  });
});
test("preflight and trust failures retain the exact project and task without inventing a run", async () => {
  mocks.attention.mockReset();
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const sub = wire.sent.find((message) => message.topic === "notify.raised")!;
  for (const [index, reason] of ["schedule_failed", "schedule_trust_required"].entries()) {
    await act(async () =>
      wire.deliver({
        type: "event",
        subId: sub.id,
        rev: String(index + 1),
        payload: {
          id: `null-${index}`,
          projectId: "p/한글",
          runId: null,
          task: "테스트/한글",
          reason,
        },
      }),
    );
    expect(useNotifications.getState().items[0]?.target).toEqual({
      to: "/runs",
      search: { projectId: "p/한글", task: "테스트/한글" },
    });
    expect(mocks.attention.mock.lastCall?.[0].target.search).not.toHaveProperty("runId");
  }
  expect(mocks.attention).toHaveBeenCalledTimes(2);
  view.rerender(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>{null}</AgentDataProvider>
    </RpcProvider>,
  );
  expect(wire.sent).toContainEqual({ type: "unsubscribe", subId: sub.id });
});

type Seeds = { projectsCache: boolean; profilesCache: boolean };
const customProfile = {
  id: "opencode-work",
  label: "OpenCode Work",
  command: "opencode",
  hooks: "opencode" as const,
  waitingPatterns: [],
};
function Seed({ projectsCache, profilesCache }: Seeds) {
  const { qc } = useRpcSession();
  if (projectsCache) qc.setQueryData(["projects.list", {}], { rev: "1", items: [{ ...projects[0], name: "app" }] });
  if (profilesCache) qc.setQueryData(["agents.profiles", {}], { items: [...profiles, customProfile] });
  return null;
}
/** Delivers one attention event per [profile, message]; the last arg is a missing task. */
async function attentionBodies(seed: Seeds, events: [string, string][], projectId = "a") {
  mocks.attention.mockReset();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <Seed {...seed} />
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const items = events.map(([profile], index) => ({
    ...task(`t${index}`, "waiting"),
    title: "같은 제목",
    profile,
    projectId,
  }));
  await act(async () => wire.reply("agents.list", { rev: "1", items }));
  const sub = wire.sent.find((message) => message.topic === "agents.attention")!;
  for (const [index, [, message]] of events.entries())
    await act(async () =>
      wire.deliver({
        type: "event",
        subId: sub.id,
        rev: String(index + 2),
        payload: { id: `t${index}`, state: "waiting", message },
      }),
    );
  return mocks.attention.mock.calls.map((call) => (call[0] as { body: string }).body);
}
const PI_TRUST = "pi가 이 폴더의 프로젝트 설정을 신뢰할지 묻고 있습니다.";
const both = { projectsCache: true, profilesCache: true };
test("same_title_agent_notices_keep_tool_identity_and_deliver_without_cache", async () => {
  expect(
    await attentionBodies(both, [
      ["claude", "입력 확인"],
      ["codex", "입력 확인"],
      ["opencode", "opencode 승인 요청: bash"],
      ["pi", "pi 승인 요청"],
      ["pi", PI_TRUST],
    ]),
  ).toEqual([
    "app · Claude Code — 입력 확인",
    "app · Codex — 입력 확인",
    "app — opencode 승인 요청: bash",
    "app — pi 승인 요청",
    `app — ${PI_TRUST}`,
  ]);
  expect(useNotifications.getState().items.find((item) => item.key === "agent:t1")?.body).toBe(
    "app · Codex — 입력 확인",
  );
  cleanup();
  useNotifications.getState().clear();
  expect(
    await attentionBodies({ projectsCache: false, profilesCache: false }, [
      ["claude", "입력 확인"],
      ["opencode", "opencode 승인 요청"],
      ["pi", PI_TRUST],
      ["pirate", "pirate 요청"],
    ]),
  ).toEqual(["claude — 입력 확인", "opencode 승인 요청", PI_TRUST, "pirate — pirate 요청"]);
});
test("a custom opencode profile takes its plugin family from hooks, not its id", async () => {
  expect(
    await attentionBodies(both, [
      ["opencode-work", "opencode 승인 요청: bash"],
      ["opencode-work", "opencodex 요청"],
    ]),
  ).toEqual(["app — opencode 승인 요청: bash", "app · OpenCode Work — opencodex 요청"]);
});
test("project and profile cache combinations never leave an empty segment", async () => {
  expect(await attentionBodies({ projectsCache: false, profilesCache: true }, [["claude", "확인"]])).toEqual([
    "Claude Code — 확인",
  ]);
  cleanup();
  mocks.attention.mockReset();
  expect(await attentionBodies({ projectsCache: true, profilesCache: false }, [["codex", "확인"]])).toEqual([
    "app · codex — 확인",
  ]);
  cleanup();
  expect(await attentionBodies({ projectsCache: true, profilesCache: true }, [["pi", "pi 승인 요청"]], "none")).toEqual(
    ["pi 승인 요청"],
  );
});

test("cache-miss agents.attention uses event title/profile/projectId fallback and idle snooze only mutes idle native toasts", async () => {
  mocks.attention.mockReset();
  useNotifications.getState().clearIdleSnooze();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <Seed projectsCache profilesCache />
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => wire.reply("agents.list", { rev: "1", items: [] }));
  const sub = wire.sent.find((message) => message.topic === "agents.attention")!;
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: sub.id,
      rev: "2",
      payload: {
        id: "new-1",
        state: "waiting",
        message: "승인 요청",
        title: "신규 작업",
        profile: "codex",
        projectId: "a",
      },
    }),
  );
  expect(mocks.attention).toHaveBeenLastCalledWith(
    expect.objectContaining({
      id: "new-1",
      title: "신규 작업 · 입력 대기",
      body: "app · Codex — 승인 요청",
    }),
  );
  act(() => useNotifications.getState().snoozeIdle(30 * 60_000));
  mocks.attention.mockReset();
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: sub.id,
      rev: "3",
      payload: {
        id: "new-1",
        state: "idle",
        message: "다음 지시를 기다립니다",
        title: "신규 작업",
        profile: "codex",
        projectId: "a",
      },
    }),
  );
  // Idle toast is muted, but notification center history is still updated.
  expect(mocks.attention).not.toHaveBeenCalled();
  expect(useNotifications.getState().items[0]?.title).toBe("신규 작업 · 다음 지시 대기");
  // Waiting state is never muted by idle snooze.
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: sub.id,
      rev: "4",
      payload: {
        id: "new-1",
        state: "waiting",
        message: "다시 승인 요청",
        title: "신규 작업",
        profile: "codex",
        projectId: "a",
      },
    }),
  );
  expect(mocks.attention).toHaveBeenCalledTimes(1);
  useNotifications.getState().clearIdleSnooze();
});

async function earlySnapshot(ids = ["a"], wire = new ProjectWire()) {
  mocks.attention.mockReset();
  mocks.badge.mockReset();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <AgentDataProvider startOnReady>
          <AttentionBridge />
        </AgentDataProvider>
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const attention = { kind: "input", message: "승인 대기", atMs: 1234, seq: 1 };
  const items = ids.map((id) => ({ ...task(id, "waiting"), attention }));
  await act(async () => wire.reply("agents.list", { rev: "1", items }));
  await waitFor(() => expect(mocks.badge).toHaveBeenCalledWith(ids.length, ids.length));
  return wire;
}

test.each(["projects.list", "agents.profiles"])("an early snapshot keeps both names after %s", async (last) => {
  const wire = await earlySnapshot();
  const projectNames = () => act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  const toolNames = () => act(async () => wire.reply("agents.profiles", { items: profiles }));
  if (last === "projects.list") {
    await toolNames();
    await projectNames();
  } else {
    await projectNames();
    await toolNames();
  }
  await waitFor(() => expect(useNotifications.getState().items[0]?.body).toBe("devbox · Claude Code — 승인 대기"));
  expect(useNotifications.getState().items).toHaveLength(1);
  expect(useNotifications.getState().unread).toBe(1);
  expect(mocks.attention).not.toHaveBeenCalled();
});

test("an early snapshot keeps read state, receipt and order if only one name lookup succeeds", async () => {
  const wire = await earlySnapshot();
  const get = useNotifications.getState;
  get().markAllRead();
  const read = get().items[0]!;
  const receipts = get().receipts;
  get().push({ key: "other", kind: "error", title: "오류", body: "" });
  const newer = get().items[0];
  await act(async () => wire.reply("agents.profiles", { items: profiles }));
  await act(async () => wire.fail("projects.list"));
  const expected = [newer, { ...read, body: "Claude Code — 승인 대기", namesRestored: true }];
  await waitFor(() => expect(get().items).toEqual(expected));
  await useNotifications.persist.rehydrate();
  expect(get()).toMatchObject({ items: expected, receipts, unread: 1 });
  expect(mocks.attention).not.toHaveBeenCalled();
});

test("an early snapshot uses the project name if the profile lookup fails first", async () => {
  const wire = await earlySnapshot();
  await act(async () => wire.fail("agents.profiles"));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await waitFor(() => expect(useNotifications.getState().items[0]?.body).toBe("devbox · claude — 승인 대기"));
  expect(mocks.attention).not.toHaveBeenCalled();
});

test("an early snapshot never overwrites a newer live prompt with the same timestamp", async () => {
  const wire = await earlySnapshot(["a", "b"]);
  const subId = wire.sent.find((message) => message.topic === "agents.attention")!.id;
  const payload = { id: "a", state: "waiting", message: "다른 요청", atMs: 1234, seq: 2 };
  await act(async () => wire.deliver({ type: "event", subId, rev: "2", payload }));
  const get = useNotifications.getState;
  const live = get().items[0];
  expect(live).toMatchObject({ body: "claude — 다른 요청", attention: { atMs: 1234, seq: 2 } });
  expect(mocks.attention).toHaveBeenCalledTimes(1);
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await act(async () => wire.reply("agents.profiles", { items: profiles }));
  await waitFor(() => expect(get().items[1]?.body).toBe("devbox · Claude Code — 승인 대기"));
  await act(async () => wire.deliver({ type: "event", subId, rev: "3", payload }));
  expect(get().items).toHaveLength(2);
  expect(get().items[0]).toEqual(live);
  expect(mocks.attention).toHaveBeenCalledTimes(1);
});

test("an early snapshot keeps both names when the first welcome is cut off before the first ACK", async () => {
  const wire = new ProjectWire();
  const deliver = wire.deliver.bind(wire);
  vi.spyOn(wire, "deliver").mockImplementationOnce((welcome) => {
    deliver(welcome);
    // Drop the queued acknowledgements before starting the next connection.
    wire.close();
    queueMicrotask(() => wire.connect());
  });
  await earlySnapshot(["a"], wire);
  expect(wire.client.welcomeCount).toBe(2);
  expect(wire.requests("agents.list")).toHaveLength(1);
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await act(async () => wire.reply("agents.profiles", { items: profiles }));
  await waitFor(() => expect(useNotifications.getState().items[0]?.body).toBe("devbox · Claude Code — 승인 대기"));
  expect(useNotifications.getState().items).toHaveLength(1);
  expect(mocks.attention).not.toHaveBeenCalled();
});
