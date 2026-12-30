import { focusManager } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Profiler } from "react";
import { useCurrentProject } from "../features/projects/store";
import { ProjectWire } from "../features/projects/test-wire";
import { useSystemView } from "../features/runs/systemView";
import * as settings from "../features/settings/open";
import { useConnection } from "../rpc/connection";
import { RpcProvider } from "../rpc/RpcProvider";
import * as history from "../workbench/history";
import { activePane } from "../workbench/layout";
import { resetWorkbench, useWorkbench } from "../workbench/store";
import { portSummary, StatusBar } from "./StatusBar";

const navigate = vi.hoisted(() => vi.fn());
const native = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigate }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));
const methods = ["runtime.summary", "observe.port_list", "observe.system"];
const gib = 1024 ** 3;
const portList = (items: unknown[], state = "read") => ({
  items,
  projectsUnavailable: false,
  containers: { state },
});
function replyStats(wire: ProjectWire, rev = "1") {
  wire.reply("runtime.summary", { rev, active: 205 });
  wire.reply("observe.port_list", portList([5173, 8080, 5173].map((port) => ({ port }))));
  wire.reply("observe.system", { memoryTotalBytes: 20 * gib, memoryAvailableBytes: 13.9 * gib });
}
afterEach(() => {
  cleanup();
  resetWorkbench();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  native.invoke.mockReset();
  native.listen.mockReset();
  useCurrentProject.setState({ id: undefined });
  focusManager.setFocused(undefined);
  vi.useRealTimers();
  vi.restoreAllMocks();
});

test("the status bar commits for connection state and daemon version but skips handshake counters", () => {
  const wire = new ProjectWire();
  // Hold the handshake so each store notification can be measured separately.
  vi.spyOn(wire, "connect").mockImplementation(() => {});
  let commits = 0;
  render(
    <RpcProvider client={wire.client}>
      <Profiler id="status" onRender={() => commits++}>
        <StatusBar />
      </Profiler>
    </RpcProvider>,
  );
  const measure = (change: () => void) => {
    const before = commits;
    act(change);
    return commits - before;
  };
  const connection = useConnection.getState();
  const failedAttempts = measure(() => connection.setFailedAttempts(1));
  const welcomeCount = measure(() => connection.setWelcomeCount(1));
  const daemonVersion = measure(() => connection.set("connecting", "1.0.0-dev"));
  expect(screen.getByText("데몬 1.0.0-dev")).toBeInTheDocument();
  const state = measure(() => connection.set("ready"));
  expect(screen.getByText("데몬 연결됨")).toBeInTheDocument();
  expect({ failedAttempts, welcomeCount, daemonVersion, state }).toEqual({
    failedAttempts: 0,
    welcomeCount: 0,
    daemonVersion: 1,
    state: 1,
  });
});

test("status queries start only visible and all stop polling while hidden or unmounted", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  let visible = false;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => (visible ? "visible" : "hidden"));
  focusManager.setFocused(false);
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  for (const method of methods) expect(wire.requests(method)).toHaveLength(0);
  await act(async () => {
    visible = true;
    fireEvent(document, new Event("visibilitychange"));
  });
  await waitFor(() => {
    for (const method of methods) expect(wire.requests(method)).toHaveLength(1);
  });
  await act(async () => replyStats(wire));
  expect(await screen.findByRole("button", { name: "실행 205" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "포트 5173, 8080" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "WSL 6.1/20GB" })).toBeInTheDocument();
  expect(wire.requests("runtime.list")).toHaveLength(0);
  expect(wire.requests("runtime.runs")).toHaveLength(0);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3100);
  });
  expect(wire.requests("runtime.summary")).toHaveLength(1);
  for (const method of methods.slice(1)) expect(wire.requests(method)).toHaveLength(2);
  const subscription = wire.sent.find(
    (message) => message.type === "subscribe" && message.topic === "runtime.changed",
  )!;
  await act(async () =>
    wire.deliver({ type: "event", subId: subscription.id, rev: "2", payload: { rev: "2", projectId: "p" } }),
  );
  await waitFor(() => expect(wire.requests("runtime.summary")).toHaveLength(2));
  await act(async () => replyStats(wire, "2"));
  await act(async () => {
    visible = false;
    fireEvent(document, new Event("visibilitychange"));
  });
  await act(async () => {
    wire.deliver({ type: "event", subId: subscription.id, rev: "3", payload: { rev: "3", projectId: "p" } });
    await vi.advanceTimersByTimeAsync(10000);
  });
  for (const method of methods) expect(wire.requests(method)).toHaveLength(2);
  await act(async () => {
    visible = true;
    fireEvent(document, new Event("visibilitychange"));
  });
  await waitFor(() => {
    for (const method of methods) expect(wire.requests(method)).toHaveLength(3);
  });
  await act(async () => replyStats(wire, "3"));
  view.rerender(
    <RpcProvider client={wire.client}>
      <div />
    </RpcProvider>,
  );
  await act(async () => {
    visible = true;
    fireEvent(document, new Event("visibilitychange"));
    await vi.advanceTimersByTimeAsync(10000);
  });
  for (const method of methods) expect(wire.requests(method)).toHaveLength(3);
});

test("status buttons navigate to existing run and observation views", async () => {
  const section = vi.spyOn(history, "goSection");
  const shown = () => [activePane(useWorkbench.getState().layout), useSystemView.getState().view];
  const system = { kind: "page", name: "system" };
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.summary")).toHaveLength(1));
  await act(async () => replyStats(wire));
  fireEvent.click(await screen.findByRole("button", { name: "실행 205" }));
  expect(section).toHaveBeenLastCalledWith("/runs");
  fireEvent.click(screen.getByRole("button", { name: "포트 5173, 8080" }));
  expect(shown()).toEqual([system, "ports"]);
  fireEvent.click(screen.getByRole("button", { name: "WSL 6.1/20GB" }));
  expect(shown()).toEqual([system, "system"]);
  expect(navigate).not.toHaveBeenCalled();
  expect(screen.queryByRole("button", { name: "앱 업데이트 정보" })).not.toBeInTheDocument();
  expect(native.invoke).not.toHaveBeenCalled();
  expect(native.listen).not.toHaveBeenCalled();
});

test("native update status opens the existing About tab without starting an updater command", async () => {
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  native.listen.mockResolvedValue(vi.fn());
  native.invoke.mockResolvedValue({
    enabled: true,
    disabledReason: null,
    phase: "ready",
    generation: 4,
    revision: 9,
    currentVersion: "1.2.3",
    availableVersion: "1.3.0",
    receivedBytes: 100,
    totalBytes: 100,
    error: null,
    nextAction: "none",
  });
  const open = vi.spyOn(settings, "openSettings");
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  const chip = await screen.findByRole("button", { name: "앱 업데이트 정보" });
  expect(chip).toHaveTextContent("업데이트 파일 준비 완료");
  fireEvent.click(chip);
  expect(open).toHaveBeenCalledWith("about");
  expect(native.invoke.mock.calls.map(([command]) => command)).toEqual(["update_status"]);
});

test("failed status queries do not masquerade as empty or zero values", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.summary")).toHaveLength(1));
  await act(async () => {
    for (const method of methods) wire.fail(method);
  });
  expect(await screen.findByRole("button", { name: "실행 조회 실패" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "포트 조회 실패" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "WSL 조회 실패" })).toBeInTheDocument();
});

test("Git chip shows current branch counts and isolates a late former-project status", async () => {
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: "p" });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("git.overview")).toHaveLength(1));
  const old = wire.request("git.overview").id;
  act(() => useCurrentProject.setState({ id: "q" }));
  await waitFor(() => expect(wire.requests("git.overview")).toHaveLength(2));
  await act(async () => {
    wire.deliver({
      type: "response",
      id: old,
      result: { branch: "old", ahead: 99, behind: 99, changed: 0, conflicted: false },
    });
    wire.reply("git.overview", { branch: "current", ahead: 2, behind: 3, changed: 2, conflicted: false });
  });
  const chip = await screen.findByRole("button", { name: "Git current ↑2 ↓3 · 변경 2 · Git 도구 열기" });
  expect(chip).toHaveTextContent("current ↑2 ↓3 · 변경 2");
  expect(chip).not.toHaveTextContent("old");
  fireEvent.click(chip);
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "source", projectId: "q" });
});

test("many ports show owned ones first, three at most, with the full list in the title", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  await act(async () => {
    wire.reply("runtime.summary", { rev: "1", active: 1 });
    const rows = [9000, 8080, 53, 5173, 22].map((port) => ({ port, runId: port === 5173 ? "r1" : null }));
    wire.reply("observe.port_list", portList(rows));
    wire.reply("observe.system", { memoryTotalBytes: 20 * gib, memoryAvailableBytes: 13.9 * gib });
  });
  const button = await screen.findByRole("button", { name: "포트 5173, 22, 53 외 2개" });
  expect(button).toHaveAttribute("title", "포트 5173, 22, 53, 8080, 9000");
});

test("a long Git cell shrinks with an ellipsis and keeps its full text in the title", async () => {
  useCurrentProject.setState({ id: "p" });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("git.overview")).toHaveLength(1));
  const branch = "feature/a-very-long-branch-name-that-would-push-the-other-cells-out";
  await act(async () => wire.reply("git.overview", { branch, ahead: 1, behind: 0, changed: 0, conflicted: false }));
  const chip = await screen.findByRole("button", { name: `Git ${branch} ↑1 ↓0 · 변경 0 · Git 도구 열기` });
  expect(chip).toHaveStyle({ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: "0" });
  expect(chip).toHaveAttribute("title", `Git ${branch} ↑1 ↓0 · 변경 0`);
  expect(screen.getByRole("contentinfo")).toHaveStyle({ whiteSpace: "nowrap" });
});

test("portSummary dedupes by port, keeps owned, and only abbreviates beyond three", () => {
  expect(portSummary([{ port: 80 }, { port: 80, runId: "r" }, { port: 22 }])).toEqual({
    shown: "80, 22",
    all: "80, 22",
  });
  expect(portSummary([{ port: 3 }, { port: 1 }, { port: 2 }]).shown).toBe("1, 2, 3");
  expect(portSummary([{ port: 4 }, { port: 3 }, { port: 1 }, { port: 2 }])).toEqual({
    shown: "1, 2, 3 외 1개",
    all: "1, 2, 3, 4",
  });
  expect(portSummary([])).toEqual({ shown: "", all: "" });
});

test("an empty port list shows 포트 없음", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  await act(async () => {
    wire.reply("runtime.summary", { rev: "1", active: 1 });
    wire.reply("observe.port_list", portList([]));
    wire.reply("observe.system", { memoryTotalBytes: 20 * gib, memoryAvailableBytes: 13.9 * gib });
  });
  expect(await screen.findByRole("button", { name: "포트 없음" })).toBeInTheDocument();
});

test("containers that could not be read are said at the end of the port title", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StatusBar />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  expect(wire.request("observe.port_list").params).toEqual({ containers: "recent" });
  await act(async () => wire.reply("observe.port_list", portList([{ port: 80 }], "tooSlow")));
  expect(await screen.findByRole("button", { name: "포트 80 · 컨테이너 제외" })).toHaveAttribute(
    "title",
    "포트 80 · Docker가 3초 안에 답하지 않아 컨테이너 포트가 빠져 있습니다.",
  );
});
