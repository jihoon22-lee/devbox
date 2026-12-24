import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { profiles, task } from "../features/agents/test-fixtures";
import { useAgentsUi } from "../features/agents/ui";
import { useNotifications } from "../features/notifications/store";
import { useCurrentProject } from "../features/projects/store";
import { ProjectWire, projects } from "../features/projects/test-wire";
import { useApiTabs } from "../features/tools/api/store";
import { useToolsView } from "../features/tools/toolsView";
import { useTransformHandoff } from "../features/tools/transforms/handoff";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { activePane } from "../workbench/layout";
import { closeTargets, openTarget } from "../workbench/open";
import { resetWorkbench, useWorkbench } from "../workbench/store";
import { moveSections } from "../workbench/test-moved";
import { useCommands } from "./commands";
import { useLayout } from "./layout";
import { Shell } from "./Shell";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn(), label: "main" }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: mocks.label }) }));
vi.mock("../features/terminal/TerminalView", () => ({
  TerminalView: ({ id }: { id: string }) => <div data-testid={`view-${id}`} />,
}));
const intent = (sequence: number, id: string) => ({ sequence, to: "/agents", search: { id, view: "list" } });
const nativeReply = async (name: string) => (name === "activity_drain" ? { events: [] } : undefined);
beforeEach(() => {
  // A workbench that a test started would otherwise stay for the next one.
  resetWorkbench();
  localStorage.clear();
  useToolsView.setState({ view: {}, path: undefined });
  mocks.invoke.mockReset();
  mocks.listen.mockReset();
  mocks.label = "main";
  mocks.invoke.mockImplementation(nativeReply);
  mocks.listen.mockResolvedValue(vi.fn());
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1280 });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: 900 });
  useLayout.setState({ listCollapsed: false, bottomOpen: false, bottomTab: "terminal" });
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  useApiTabs.getState().reset();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  window.history.replaceState({}, "", "/");
  vi.unstubAllGlobals();
});
// Registry keyed by event name: the StrictMode double mount may call listen twice, but only live registrations count.
function trackListeners() {
  const live = new Map<string, Set<(event: { payload: unknown }) => void>>();
  mocks.listen.mockImplementation(async (name: string, callback) => {
    const callbacks = live.get(name) ?? new Set();
    callbacks.add(callback);
    live.set(name, callbacks);
    return () => callbacks.delete(callback);
  });
  return {
    count: (name: string) => live.get(name)?.size ?? 0,
    names: () => [...live].filter(([, callbacks]) => callbacks.size > 0).map(([name]) => name),
    emit: (name: string, payload: unknown) => live.get(name)?.forEach((callback) => callback({ payload })),
  };
}
async function setup() {
  const wire = new ProjectWire();
  const view = render(
    <StrictMode>
      <RpcProvider client={wire.client}>
        <TooltipProvider>
          <Shell />
        </TooltipProvider>
      </RpcProvider>
    </StrictMode>,
  );
  await waitFor(() => expect(wire.requests("agents.list").length).toBeGreaterThan(0));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items: projects });
    wire.reply("agents.list", { rev: "1", items: [task("a1", "waiting"), task("b2", "idle")] });
    wire.reply("agents.profiles", { items: profiles });
  });
  return { wire, view };
}
test("main Shell consumes cold intent after mounting and second-instance activation opens list detail from grid", async () => {
  window.history.replaceState({}, "", "/notes?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  const listeners = trackListeners();
  mocks.invoke.mockImplementation(async (name) =>
    name === "pending_navigation" ? intent(1, "a1") : nativeReply(name),
  );
  const { wire, view } = await setup();
  const shown = () => activePane(useWorkbench.getState().layout);
  await waitFor(() => expect(shown()).toEqual({ kind: "agent", id: "a1" }));
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("acknowledge_navigation", { sequence: 1 }));
  expect(window.location.pathname).toBe("/agents");
  expect(window.location.search).toContain("gateway=");
  // The pending native notification queue and direct popout requests have separate listeners.
  await waitFor(() => expect(listeners.count("devbox://update")).toBe(1));
  await waitFor(() => expect(listeners.count("devbox://window-shown")).toBe(1));
  expect(listeners.count("devbox://navigate")).toBe(1);
  expect(listeners.names().sort()).toEqual([
    "devbox://navigate",
    "devbox://open-main",
    "devbox://update",
    "devbox://window-shown",
  ]);
  const subscriptions = wire.sent.filter((message) => message.topic === "agents.attention");
  fireEvent.click(screen.getByRole("button", { name: "격자" }));
  expect(shown()).toEqual({ kind: "page", name: "agents-grid" });
  await act(async () => listeners.emit("devbox://navigate", intent(2, "b2")));
  await waitFor(() => expect(shown()).toEqual({ kind: "agent", id: "b2" }));
  expect(wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(subscriptions.length);
  view.unmount();
  expect(listeners.names()).toEqual([]);
});
test("the main window runs only navigation requests, preserving its own connection, dialog and API ownership", async () => {
  window.history.replaceState({}, "", "/agents?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  const listeners = trackListeners();
  const { wire, view } = await setup();
  await waitFor(() => expect(listeners.count("devbox://open-main")).toBe(1));
  const receive = (payload: unknown) => act(async () => listeners.emit("devbox://open-main", payload));
  const unsafe = vi.fn();
  const stop = useCommands.getState().register({ id: "projects.launch", label: "시작 구성 실행", run: unsafe });
  await receive("projects.launch");
  await receive("tools.api.new");
  await receive("term.new");
  await receive("go./tools?path=invalid");
  expect(unsafe).not.toHaveBeenCalled();
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(useApiTabs.getState().tabs).toHaveLength(0);
  expect(window.location.pathname).toBe("/agents");
  stop();
  await receive("go./notes");
  await waitFor(() => expect(window.location.pathname).toBe("/notes"));
  expect(window.location.search).toContain("gateway=");
  await receive("agents.nextWaiting");
  await waitFor(() => expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "a1" }));
  await receive("palette");
  const search = await screen.findByRole("combobox", { name: "명령 검색" });
  await receive("go./tools");
  expect(window.location.pathname).toBe("/agents");
  fireEvent.change(search, { target: { value: "새 API 요청" } });
  fireEvent.keyDown(search, { key: "Enter" });
  await screen.findByRole("region", { name: "도구" });
  expect(useApiTabs.getState().tabs).toHaveLength(1);
  expect(window.location.search).toContain("renderer=dom");
  view.unmount();
  expect(listeners.names()).toEqual([]);
});

test("a popout must not replace the current transform input without consent, including consecutive requests", async () => {
  await import("../features/tools/transforms/TransformsPage");
  window.history.replaceState({}, "", "/tools?view=transforms&tool=json-format");
  const listeners = trackListeners();
  await setup();
  const input = await screen.findByRole("textbox", { name: "입력" });
  const draft = '{"draft":"owned"}';
  const selection = { text: '{"from":"editor"}', source: "editor" };
  const another = { text: '{"from":"terminal"}', source: "terminal" };
  fireEvent.change(input, { target: { value: draft } });
  const writes = vi.spyOn(Storage.prototype, "setItem");
  const sendBoth = () =>
    act(async () => {
      listeners.emit("devbox://open-main", selection);
      listeners.emit("devbox://open-main", another);
    });
  await sendBoth();
  expect(screen.getByRole("textbox", { name: "입력", hidden: true })).toHaveValue(draft);
  expect(await screen.findByRole("dialog", { name: "분리 창에서 선택한 내용을 열까요?" })).not.toHaveTextContent(
    selection.text,
  );
  expect(input).toHaveValue(draft);
  expect(useTransformHandoff.getState().pending).toBeNull();
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(input).toHaveValue(draft);
  expect(useTransformHandoff.getState().pending).toBeNull();
  await sendBoth();
  fireEvent.click(screen.getByRole("button", { name: "변환 도구에서 열기" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "입력" })).toHaveValue(selection.text));
  expect(JSON.stringify(writes.mock.calls)).not.toContain("editor");
  expect(location.href).not.toContain("editor");
});

test("a popout's text asks first also when the typed converter input is in a hidden tab", async () => {
  await import("../features/tools/transforms/TransformsPage");
  window.history.replaceState({}, "", "/tools?view=transforms&tool=case");
  const listeners = trackListeners();
  await setup();
  const draft = '{"draft":"hidden"}';
  fireEvent.change(await screen.findByRole("textbox", { name: "입력" }), { target: { value: draft } });
  // Away from the tools section and its pane: nothing typed is on the screen now.
  await act(async () => void openTarget({ kind: "run", id: "away" }));
  await act(async () => listeners.emit("devbox://open-main", "go./notes"));
  fireEvent.click(await screen.findByRole("button", { name: "화면 열기" }));
  await waitFor(() => expect(location.pathname).toBe("/notes"));
  const send = () =>
    act(async () => listeners.emit("devbox://open-main", { text: '{"from":"editor"}', source: "editor" }));
  await send();
  fireEvent.click(await screen.findByRole("button", { name: "취소" }));
  await act(async () => void openTarget({ kind: "page", name: "tools" }));
  expect(await screen.findByRole("textbox", { name: "입력" })).toHaveValue(draft);
  await act(async () => void openTarget({ kind: "run", id: "away" }));
  await send();
  fireEvent.click(await screen.findByRole("button", { name: "변환 도구에서 열기" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "입력" })).toHaveValue('{"from":"editor"}'));
  // Once the pane is closed there is nothing to lose.
  await act(async () => void (await closeTargets(["page:tools"])));
  await act(async () => listeners.emit("devbox://open-main", "go./notes"));
  const confirm = screen.queryByRole("button", { name: "화면 열기" });
  if (confirm) fireEvent.click(confirm);
  await waitFor(() => expect(location.pathname).toBe("/notes"));
  await send();
  await waitFor(() => expect(screen.getByRole("textbox", { name: "입력" })).toHaveValue('{"from":"editor"}'));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a popout section shortcut keeps the current WebSocket URL until the main window approves", async () => {
  window.history.replaceState({}, "", "/tools?view=api&tool=websocket");
  const listeners = trackListeners();
  const { wire } = await setup();
  const input = await screen.findByRole("textbox", { name: "URL" });
  fireEvent.change(input, { target: { value: "wss://example.invalid" } });
  const receive = (value: unknown) => act(async () => listeners.emit("devbox://open-main", value));
  await receive("go./notes");
  expect(location.pathname).toBe("/tools");
  expect(await screen.findByRole("dialog", { name: "분리 창에서 요청한 화면을 열까요?" })).toHaveTextContent(
    "노트 열기",
  );
  await receive({ newAgent: { kind: "terminal", id: "t1" } });
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(input).toHaveValue("wss://example.invalid");
  expect(screen.queryByRole("dialog")).toBeNull();
  await receive("go./notes");
  await receive("go./runs");
  expect(screen.getByRole("dialog")).toHaveTextContent("노트 열기");
  fireEvent.click(screen.getByRole("button", { name: "화면 열기" }));
  await waitFor(() => expect(location.pathname).toBe("/notes"));
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a popout task link waits for confirmation without saving the current webhook rule", async () => {
  window.history.replaceState({}, "", "/tools?view=webhooks");
  const listeners = trackListeners();
  const { wire } = await setup();
  await waitFor(() => expect(wire.requests("webhooks.listeners")).toHaveLength(1));
  await act(async () =>
    wire.reply("webhooks.listeners", { items: [{ id: "one", port: 8081, lan: false, running: false, addresses: [] }] }),
  );
  const input = await screen.findByRole("textbox", { name: "응답 본문" });
  fireEvent.change(input, { target: { value: "fixture-draft" } });
  await act(async () => listeners.emit("devbox://open-main", { agent: "created" }));
  const dialog = await screen.findByRole("dialog");
  expect(dialog).toHaveTextContent("에이전트 작업 열기");
  expect(dialog).not.toHaveTextContent("fixture-draft");
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(input).toHaveValue("fixture-draft");
  expect(wire.requests("webhooks.rule_upsert")).toHaveLength(0);
  expect(wire.requests("webhooks.start")).toHaveLength(0);
  expect(location.pathname).toBe("/tools");
});

test("a persistent gRPC method list permits the popout palette without changing the current view", async () => {
  window.history.replaceState({}, "", "/tools?view=api&tool=grpc");
  const listeners = trackListeners();
  await setup();
  await screen.findByRole("listbox", { name: "메서드" });
  const input = screen.getByRole("textbox", { name: "메서드 필터" });
  fireEvent.change(input, { target: { value: "owned" } });
  await act(async () => listeners.emit("devbox://open-main", "palette"));
  await screen.findByRole("combobox", { name: "명령 검색" });
  expect(input).toHaveValue("owned");
  expect(location.pathname).toBe("/tools");
});

test("section shortcuts and mouse back work beside the permanent gRPC method list", async () => {
  window.history.replaceState({}, "", "/tools?view=api&tool=grpc");
  await setup();
  await screen.findByRole("listbox", { name: "메서드" });
  const back = vi.spyOn(window.history, "back").mockImplementation(() => {});
  try {
    fireEvent.mouseUp(window, { button: 3 });
    expect(back).toHaveBeenCalledOnce();
  } finally {
    back.mockRestore();
  }
  fireEvent.keyDown(window, { code: "Digit1", ctrlKey: true });
  await waitFor(() => expect(location.pathname).toBe("/agents"));
});

test("a settings draft stays in place on cancelling a popout request and no shortcut is applied", async () => {
  window.history.replaceState({}, "", "/settings?tab=shortcuts");
  const listeners = trackListeners();
  mocks.invoke.mockImplementation(async (name) =>
    name === "shortcut_status"
      ? { palette: "Ctrl+Alt+P", capture: "Ctrl+Alt+N", bottomTerminal: null }
      : nativeReply(name),
  );
  await setup();
  const input = await screen.findByRole("textbox", { name: "명령 팔레트 전역 단축키" });
  fireEvent.change(input, { target: { value: "Ctrl+Alt+J" } });
  await act(async () => listeners.emit("devbox://open-main", "settings.tab.general"));
  fireEvent.click(await screen.findByRole("button", { name: "취소" }));
  expect(input).toHaveValue("Ctrl+Alt+J");
  expect(mocks.invoke.mock.calls.some(([name]) => name === "configure_shortcuts")).toBe(false);
});
test("a native popout cannot load a main section, subscribe to navigation or invoke native counts", async () => {
  mocks.label = "popout-agent-a1";
  window.history.replaceState({}, "", "/tools?renderer=dom");
  const listeners = trackListeners();
  const { wire, view } = await setup();
  await screen.findByText("이 화면은 주 창에서 열 수 있습니다");
  expect(screen.queryByRole("navigation", { name: "섹션" })).toBeNull();
  expect(useCommands.getState().items.has("tools.api.new")).toBe(false);
  expect(listeners.names()).toEqual([]);
  expect(mocks.invoke).not.toHaveBeenCalled();
  expect(wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(0);
  view.unmount();
  expect(listeners.names()).toEqual([]);
});
test("global bottom terminal brings a background open panel forward and focuses the existing session, while foreground open panel hides", async () => {
  const { view } = await setup();
  const { useNativeRuntime } = await import("./nativeRuntime");
  act(() => useLayout.setState({ bottomOpen: true }));
  act(() => useNativeRuntime.getState().push({ kind: "bottom-terminal", wasFocused: false }));
  await waitFor(() => expect(useNativeRuntime.getState().bottomFocus).toBeGreaterThan(0));
  expect(useLayout.getState().bottomOpen).toBe(true);
  expect(mocks.invoke).not.toHaveBeenCalledWith("hide_main");
  act(() => useNativeRuntime.getState().push({ kind: "bottom-terminal", wasFocused: true }));
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("hide_main"));
  expect(useLayout.getState().bottomOpen).toBe(true);
  // When another bottom tab is active, the global shortcut switches to terminal instead of hiding main.
  mocks.invoke.mockClear();
  act(() => useLayout.setState({ bottomOpen: true, bottomTab: "logs" }));
  act(() => useNativeRuntime.getState().push({ kind: "bottom-terminal", wasFocused: true }));
  await waitFor(() => expect(useLayout.getState().bottomTab).toBe("terminal"));
  expect(mocks.invoke).not.toHaveBeenCalledWith("hide_main");
  view.unmount();
});
test("global palette preserves route search and queues while an existing modal is open", async () => {
  window.history.replaceState({}, "", "/notes?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  const { view } = await setup();
  const { useNativeRuntime } = await import("./nativeRuntime");
  const blocker = document.createElement("div");
  blocker.setAttribute("role", "dialog");
  document.body.append(blocker);
  act(() => useNativeRuntime.getState().push({ kind: "palette" }));
  expect(screen.queryByRole("combobox", { name: "명령 검색" })).not.toBeInTheDocument();
  await act(async () => blocker.remove());
  expect(await screen.findByRole("combobox", { name: "명령 검색" })).toBeVisible();
  expect(window.location.search).toContain("gateway=");
  expect(window.location.search).toContain("renderer=dom");
  view.unmount();
});

const shell = (id: string, projectId: string | null = null) => ({
  id,
  projectId,
  title: "하단",
  cwd: "/fixture",
  command: "bash",
  kind: "shell",
  alive: true,
  createdMs: 1,
});
async function replyShells(wire: ProjectWire, items: unknown[]) {
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(0));
  await act(async () => wire.reply("terminal.list", { rev: "1", items }));
}
test.each(["all", "unlinked", "a"])(
  "the tray and Ctrl+` attach the live bottom shell of %s without creating one",
  async (scope) => {
    const key = scope === "a" ? "project:a" : "none";
    localStorage.setItem(`devbox.bottomTerminal.${key}`, "live");
    if (scope === "a") useCurrentProject.getState().set("a");
    else if (scope === "unlinked") useCurrentProject.getState().showUnlinked();
    else useCurrentProject.getState().set(undefined);
    // A screen with no list of shells of its own, so that opening the panel reads them anew.
    window.history.replaceState({}, "", "/settings");
    try {
      const { wire, view } = await setup();
      const { useNativeRuntime } = await import("./nativeRuntime");
      act(() => useNativeRuntime.getState().push({ kind: "bottom-terminal", wasFocused: false }));
      await replyShells(wire, [shell("live", scope === "a" ? "a" : null)]);
      expect(await screen.findByTestId("view-live")).toBeInTheDocument();
      fireEvent.keyDown(window, { code: "Backquote", ctrlKey: true });
      expect(screen.queryByTestId("view-live")).toBeNull();
      const before = wire.requests("terminal.list").length;
      fireEvent.keyDown(window, { code: "Backquote", ctrlKey: true });
      await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(before));
      await replyShells(wire, [shell("live", scope === "a" ? "a" : null)]);
      expect(await screen.findByTestId("view-live")).toBeInTheDocument();
      expect(wire.requests("terminal.create")).toHaveLength(0);
      view.unmount();
    } finally {
      useCurrentProject.getState().set(undefined);
      localStorage.clear();
    }
  },
);
test("leaving a project for everything with the bottom panel open creates no shell", async () => {
  localStorage.setItem("devbox.bottomTerminal.project:a", "mine");
  // Open without a project and as restored, so this panel never creates a shell there.
  useLayout.setState({ bottomOpen: true, restoreBottom: true });
  try {
    const { wire, view } = await setup();
    const answer = async (text: () => HTMLElement) =>
      // A new panel may join a fetch already in flight, so answer every list request until it settles.
      waitFor(async () => {
        await act(async () => {
          for (const { id } of wire.requests("terminal.list"))
            wire.deliver({ type: "response", id, result: { rev: "1", items: [shell("mine", "a")] } });
        });
        expect(text()).toBeInTheDocument();
      });
    act(() => useCurrentProject.getState().set("a"));
    await answer(() => screen.getByTestId("view-mine"));
    // Close it and open it again, so that what is left open is a panel the user opened.
    fireEvent.keyDown(window, { code: "Backquote", ctrlKey: true });
    expect(screen.queryByTestId("view-mine")).toBeNull();
    fireEvent.keyDown(window, { code: "Backquote", ctrlKey: true });
    await answer(() => screen.getByTestId("view-mine"));
    expect(useLayout.getState()).toMatchObject({ bottomOpen: true, restoreBottom: false });
    await act(async () => useCurrentProject.getState().set(undefined));
    await answer(() => screen.getByText("다시 연결할 하단 터미널이 없습니다"));
    expect(useLayout.getState().bottomOpen).toBe(true);
    expect(wire.requests("terminal.create")).toHaveLength(0);
    view.unmount();
  } finally {
    useCurrentProject.getState().set(undefined);
    localStorage.clear();
  }
});
test("a native popout whose project disappeared leaves the saved layouts alone", async () => {
  mocks.label = "popout-agent-a1";
  // The main window saved both: a popout shares the storage and must write neither.
  localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id: "gone" }, version: 0 }));
  localStorage.setItem("devbox.workbench", "as the main window left it");
  useCurrentProject.setState({ id: "gone" });
  const stored = () => [localStorage.getItem("devbox.currentProject"), localStorage.getItem("devbox.workbench")];
  const before = stored();
  window.history.replaceState({}, "", "/tools");
  try {
    const { view } = await setup();
    await waitFor(() => expect(useCurrentProject.getState().id).toBeUndefined());
    expect(stored()).toEqual(before);
    view.unmount();
  } finally {
    useCurrentProject.getState().set(undefined);
    localStorage.clear();
  }
});

test.each(["new task dialog", "Korean composition"])(
  "a notification that arrives during a %s only adds its tab",
  async (during) => {
    resetWorkbench();
    useNotifications.getState().clear();
    const restore = moveSections("/agents");
    window.history.replaceState({}, "", "/agents");
    const listeners = trackListeners();
    const { view } = await setup();
    await waitFor(() => expect(listeners.count("devbox://navigate")).toBe(1));
    act(() => void openTarget({ kind: "run", id: "seen" }));
    act(() => {
      useNotifications.getState().push({ key: "agent:a1", id: "a1", kind: "agent", title: "작업", body: "" });
    });
    let field: HTMLTextAreaElement;
    if (during === "new task dialog") {
      act(() => useAgentsUi.getState().setCreating(true));
      field = (await screen.findByRole("textbox", { name: "지시문" })) as HTMLTextAreaElement;
      act(() => field.focus());
    } else {
      field = document.querySelector("main")!.appendChild(document.createElement("textarea"));
      act(() => field.focus());
      fireEvent.compositionStart(field);
    }
    fireEvent.change(field, { target: { value: "쓰던 글" } });

    await act(async () => listeners.emit("devbox://navigate", intent(1, "a1")));
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("acknowledge_navigation", { sequence: 1 }));

    const { layout } = useWorkbench.getState();
    expect(layout.tabs).toHaveLength(2);
    expect(activePane(layout)).toEqual({ kind: "run", id: "seen" });
    expect(document.activeElement).toBe(field);
    expect(field).toHaveValue("쓰던 글");
    expect(useNotifications.getState().unread).toBe(1);
    expect(mocks.invoke.mock.calls.filter(([name]) => name === "acknowledge_navigation")).toHaveLength(1);
    act(() => useAgentsUi.getState().setCreating(false));
    view.unmount();
    restore();
    resetWorkbench();
  },
);

test("typing Korean in the new-task dialog while a task starts to wait, and a popout's requests, move nothing", async () => {
  useNotifications.getState().clear();
  window.history.replaceState({}, "", "/notes");
  const listeners = trackListeners();
  const { wire, view } = await setup();
  await waitFor(() => expect(listeners.count("devbox://open-main")).toBe(1));
  await waitFor(() => expect(wire.sent.some((message) => message.topic === "agents.attention")).toBe(true));
  act(() => void openTarget({ kind: "run", id: "seen" }));
  act(() => useAgentsUi.getState().setCreating(true));
  const field = (await screen.findByRole("textbox", { name: "지시문" })) as HTMLTextAreaElement;
  act(() => field.focus());
  fireEvent.compositionStart(field);
  fireEvent.input(field, { target: { value: "쓰던 글" } });

  const subscription = wire.sent.filter((message) => message.topic === "agents.attention").at(-1)!;
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: subscription.id,
      rev: "2",
      payload: { id: "a1", state: "waiting", message: "입력 확인" },
    }),
  );
  expect(useNotifications.getState().unread).toBe(1);
  expect(useWorkbench.getState().layout.tabs).toHaveLength(1);
  expect(document.activeElement).toBe(field);

  await act(async () => listeners.emit("devbox://open-main", "agents.new"));
  // Dropped under the dialog: run, it would bring the agents list.
  await act(async () => listeners.emit("devbox://open-main", { newAgent: null }));
  await act(async () => listeners.emit("devbox://open-main", { agent: "a1" }));
  const { layout } = useWorkbench.getState();
  expect(layout.tabs).toHaveLength(2);
  expect(activePane(layout)).toEqual({ kind: "run", id: "seen" });
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  expect(window.location.pathname).toBe("/notes");
  expect(document.activeElement).toBe(field);
  expect(field).toHaveValue("쓰던 글");
  act(() => useAgentsUi.getState().setCreating(false));
  view.unmount();
});
