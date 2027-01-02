import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useStartDraft } from "../features/agents/start/startDraft";
import { profiles, task } from "../features/agents/test-fixtures";
import { useAgentsUi } from "../features/agents/ui";
import { useCurrentProject } from "../features/projects/store";
import { ProjectWire, projects } from "../features/projects/test-wire";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { activePane } from "../workbench/layout";
import { resetWorkbench, useWorkbench } from "../workbench/store";
import { useCommands } from "./commands";
import { useLayout } from "./layout";
import { Shell } from "./Shell";

vi.mock("../features/terminal/TerminalView", () => ({ TerminalView: () => <div /> }));

const shownTask = () => {
  const target = activePane(useWorkbench.getState().layout);
  return target?.kind === "agent" ? target.id : undefined;
};

async function setup(path: string) {
  useAgentsUi.getState().setCreating(false);
  useStartDraft.getState().clear();
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1280 });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: 900 });
  useLayout.setState({ listCollapsed: false, bottomOpen: false });
  window.history.replaceState({}, "", path);
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  const wire = new ProjectWire({ trustNotRequired: true });
  const view = render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items: projects });
    wire.reply("agents.list", {
      rev: "1",
      items: [task("w", "waiting", 1), task("i", "idle", 2), task("f", "failed", 3)],
    });
    wire.reply("agents.profiles", { items: profiles });
  });
  return { wire, view };
}
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", "/");
});

test("shared badges and global waiting navigation work outside agents and preserve connection search", async () => {
  const { wire, view } = await setup("/notes?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  // An idle task alone adds no badge. The failure and real request both count.
  expect(await screen.findByLabelText("주의가 필요한 에이전트 작업 2개")).toHaveAttribute("data-tone", "danger");
  expect(screen.getByRole("button", { name: "에이전트 3(입력 대기 1)" })).toBeInTheDocument();
  expect(wire.requests("agents.resources")).toHaveLength(0);
  const subscription = wire.sent.find((message) => message.topic === "agents.changed")!;
  await act(async () =>
    wire.deliver({ type: "event", subId: subscription.id, rev: "2", payload: { rev: "2", id: "new-waiting" } }),
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(2));
  await act(async () =>
    wire.reply("agents.list", {
      rev: "2",
      items: [task("w", "waiting", 1), task("i", "idle", 2), task("f", "failed", 3), task("new-waiting", "waiting", 4)],
    }),
  );
  expect(await screen.findByRole("button", { name: "에이전트 4(입력 대기 2)" })).toBeInTheDocument();
  expect(screen.getByLabelText("주의가 필요한 에이전트 작업 3개")).toBeInTheDocument();
  fireEvent.keyDown(window, { code: "KeyJ", ctrlKey: true, shiftKey: true });
  await waitFor(() => expect(shownTask()).toBe("w"));
  // The list on the left is still the notes'.
  expect(window.location.pathname).toBe("/notes");
  expect(window.location.search).toContain("gateway=");
  expect(window.location.search).toContain("renderer=dom");
  act(() => useCommands.getState().items.get("agents.nextWaiting")!.run());
  await waitFor(() => expect(shownTask()).toBe("new-waiting"));
  act(() => useCommands.getState().items.get("agents.nextWaiting")!.run());
  await waitFor(() => expect(shownTask()).toBe("w"));
  await act(async () =>
    wire.deliver({ type: "event", subId: subscription.id, rev: "3", payload: { rev: "3", id: "i" } }),
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(3));
  await act(async () =>
    wire.reply("agents.list", {
      rev: "3",
      items: [task("w", "idle", 5), task("i", "idle", 6), task("f", "failed", 3), task("new-waiting", "idle", 7)],
      inbox: [
        {
          id: "i",
          parentId: null,
          mark: "response",
          kind: "result",
          atMs: 6,
          seq: null,
          request: null,
          requester: null,
          untilMs: null,
          unread: true,
          newsId: null,
        },
      ],
    }),
  );
  expect(await screen.findByRole("button", { name: "에이전트 4(입력 대기 0)" })).toBeInTheDocument();
  expect(screen.getByLabelText("주의가 필요한 에이전트 작업 2개")).toBeInTheDocument();
  act(() => useCommands.getState().items.get("agents.nextWaiting")!.run());
  await waitFor(() => expect(shownTask()).toBe("i"));
  expect(wire.requests("agents.list")).toHaveLength(3);
  expect(wire.sent.filter((m) => m.topic === "agents.changed")).toHaveLength(1);
  view.unmount();
  expect(useCommands.getState().items.has("agents.new")).toBe(false);
});

test("global new opens a single dialog and IME/modal guards block duplicate shortcuts", async () => {
  await setup("/notes?renderer=dom");
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true, shiftKey: true, isComposing: true });
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true, shiftKey: true });
  expect(await screen.findAllByRole("dialog", { name: "새 에이전트 작업" })).toHaveLength(1);
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true, shiftKey: true });
  expect(screen.getAllByRole("dialog", { name: "새 에이전트 작업" })).toHaveLength(1);
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("unknown selected id presents typed detail error in its pane and keeps gateway", async () => {
  const { wire } = await setup("/agents?id=missing&view=invalid&gateway=ws%3A%2F%2Ffixture&renderer=webgl");
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.get").id,
      error: { code: "agents.not_found", detail: { id: "missing" } },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("에이전트 작업을 찾을 수 없습니다");
  expect(window.location.search).toContain("gateway=");
  expect(shownTask()).toBe("missing");
});

test("confirmed new selection survives stale list and a failed refresh", async () => {
  const { wire } = await setup("/notes?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  act(() => useCommands.getState().items.get("agents.new")!.run());
  expect(await screen.findByRole("dialog", { name: "새 에이전트 작업" })).toBeInTheDocument();
  // No current project is required: a new folder of the task's own starts right away.
  expect(screen.getByRole("radio", { name: "독립 폴더" })).toBeChecked();
  await userEvent.type(screen.getByLabelText("제목"), "New task");
  await userEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  await act(async () => wire.reply("agents.start", { ...task("new", "preparing"), title: "New task" }));
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(2));
  await act(async () => wire.fail("agents.list"));
  await waitFor(() => expect(shownTask()).toBe("new"));
  expect(screen.queryByRole("dialog")).toBeNull();
  // The started task's pane takes the focus, not what had it before the dialog.
  await waitFor(() => expect(document.activeElement).toHaveAttribute("data-pane-target", "agent:new"));
  expect(await screen.findByRole("article", { name: "에이전트 작업 상세" })).toHaveTextContent("New task");
  expect(window.location.search).toContain("gateway=");
});

test("duplicates_closed_task_from_its_project_only_after_explicit_start", async () => {
  // The current project is another one, so only the task can have put "family" in the form.
  useCurrentProject.getState().set("a");
  try {
    const { wire } = await setup("/agents?id=c&gateway=ws%3A%2F%2Ffixture&renderer=dom");
    await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
    await act(async () =>
      wire.reply("agents.get", {
        ...task("c", "closed", 4),
        projectId: "b",
        closedHow: "merged",
        prompt: "원래 지시",
        followUps: [{ atMs: 5, text: "이어서 보낸 지시", instructionId: "x", delivery: "delivered" }],
      }),
    );
    await userEvent.click(await screen.findByRole("button", { name: "같은 지시로 새 작업" }));
    const dialog = await screen.findByRole("dialog", { name: "새 에이전트 작업" });
    // The task's first prompt, not what was sent after it, and the task's own project.
    expect(within(dialog).getByLabelText("지시문")).toHaveValue("원래 지시");
    await waitFor(() => expect(within(dialog).getByRole("combobox", { name: "프로젝트" })).toHaveTextContent("family"));
    // Everything else keeps the form's usual defaults.
    expect(within(dialog).getByLabelText("제목")).toHaveValue("");
    expect(within(dialog).getByLabelText("기준 브랜치")).toHaveValue("");
    expect(within(dialog).getByRole("radio", { name: "작업 폴더" })).toBeChecked();
    await waitFor(() => expect(wire.requests("projects.prompts")).toHaveLength(1));
    expect(wire.request("projects.prompts").params).toEqual({ id: "b" });
    await act(async () => wire.reply("projects.prompts", { items: [] }));
    await userEvent.type(within(dialog).getByLabelText("제목"), "Again");
    // Opening and filling the form starts nothing.
    expect(wire.requests("agents.start")).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole("button", { name: "시작" }));
    await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
    expect(wire.request("agents.start").params).toMatchObject({
      target: { kind: "worktree", projectId: "b", baseBranch: null },
      title: "Again",
      prompt: "원래 지시",
    });
  } finally {
    act(() => useCurrentProject.getState().set(undefined));
  }
});

test("new command from palette keeps the created dialog input focused", async () => {
  await setup("/notes");
  fireEvent.keyDown(window, { code: "KeyP", ctrlKey: true, shiftKey: true });
  await userEvent.type(await screen.findByRole("combobox", { name: "명령 검색" }), "새 에이전트");
  await userEvent.keyboard("{Enter}");
  expect(await screen.findByLabelText("지시문")).toHaveFocus();
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
});

test("detail uses live terminal status despite missing CLI session metadata; explicit instruct focuses without polling theft", async () => {
  const { wire } = await setup("/agents?id=w&gateway=ws%3A%2F%2Ffixture&renderer=dom");
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  // Idle, not waiting: a waiting task with a live session offers [터미널에서 응답] instead of [이어서 지시].
  await act(async () => wire.reply("agents.get", { ...task("w", "idle"), sessionId: null }));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  expect(screen.getByRole("button", { name: "세션 확인 중…" })).toBeDisabled();
  const request = wire.request("terminal.list");
  // Whatever project the task has, the one complete list answers for its terminal.
  expect(request.params).toEqual({ projectId: null });
  await act(async () => wire.deliver({ type: "response", id: request.id, error: { code: "internal" } }));
  await screen.findByRole("alert");
  expect(screen.getByRole("button", { name: "세션 확인 중…" })).toBeDisabled();
  await userEvent.click(screen.getByRole("button", { name: "다시 확인" }));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () =>
    wire.reply("terminal.list", {
      rev: "1",
      items: [
        {
          id: "t",
          projectId: "a",
          title: "agent",
          cwd: "/fixture",
          kind: "agent",
          alive: false,
          command: "fixture",
          createdMs: 1,
        },
      ],
    }),
  );
  await waitFor(() => expect(screen.getByRole("button", { name: "재개" })).toBeEnabled());
  const subscription = wire.sent.filter((message) => message.topic === "terminal.changed").at(-1)!;
  await act(async () => wire.deliver({ type: "event", subId: subscription.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(3));
  await act(async () =>
    wire.reply("terminal.list", {
      rev: "2",
      items: [
        {
          id: "t",
          projectId: "a",
          title: "agent",
          cwd: "/fixture",
          kind: "agent",
          alive: true,
          command: "fixture",
          createdMs: 1,
        },
      ],
    }),
  );
  const box = await screen.findByLabelText("에이전트에게 보낼 지시");
  await waitFor(() => expect(screen.getByRole("button", { name: "이어서 지시" })).toBeEnabled());
  await userEvent.click(screen.getByRole("button", { name: "이어서 지시" }));
  expect(box).toHaveFocus();
  fireEvent.change(box, { target: { value: "초안 유지" } });
  await userEvent.click(screen.getByRole("tab", { name: "변경" }));
  expect(box).toHaveValue("초안 유지");
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.changes", {
      base: "main",
      ahead: 0,
      behind: 1,
      headOid: "h",
      baseOid: "b",
      prefix: "",
      files: [],
    }),
  );
  expect(screen.getByRole("tab", { name: "변경" })).toHaveFocus();
  expect(box).not.toHaveFocus();
  await waitFor(() => expect(screen.getByRole("tabpanel", { name: "변경" })).toHaveTextContent("뒤처짐 1"));
  expect(wire.requests("agents.resources")).toHaveLength(1);
  expect(wire.sent.filter((message) => message.topic === "agents.changed")).toHaveLength(1);
});
test("agent popout mounts full detail without frame and retains gateway/renderer", async () => {
  const { wire } = await setup("/popout/agent/w?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  expect(await screen.findByRole("article", { name: "에이전트 작업 상세" })).toHaveTextContent("작업 w");
  expect(screen.getByRole("tab", { name: "변경" })).toBeInTheDocument();
  expect(screen.queryByRole("navigation", { name: "섹션" })).toBeNull();
  expect(window.location.search).toContain("gateway=");
  expect(window.location.search).toContain("renderer=dom");
  expect(wire.requests("agents.list")).toHaveLength(1);
});

test("the popout agent window offers no [같은 지시로 새 작업]; the main detail does", async () => {
  const popout = await setup("/popout/agent/w?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  const detail = await screen.findByRole("article", { name: "에이전트 작업 상세" });
  expect(detail).toHaveTextContent("작업 w");
  expect(within(detail).getByRole("tab", { name: "지시" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "같은 지시로 새 작업" })).toBeNull();
  popout.view.unmount();
  await setup("/agents?id=w&gateway=ws%3A%2F%2Ffixture&renderer=dom");
  const main = await screen.findByRole("article", { name: "에이전트 작업 상세" });
  expect(within(main).getByRole("button", { name: "같은 지시로 새 작업" })).toBeInTheDocument();
});

test("a grid tile keeps routing search and popout grid never mounts attention bridge", async () => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const { wire, view } = await setup("/agents?view=grid&gateway=ws%3A%2F%2Ffixture&renderer=dom");
  expect(await screen.findByRole("button", { name: "작업 w 터미널 미리보기" })).toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "작업 w 터미널 미리보기" }));
  await waitFor(() => expect(shownTask()).toBe("w"));
  expect(window.location.search).toContain("gateway=");
  expect(window.location.search).toContain("renderer=dom");
  expect(wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(1);
  view.unmount();
  const popout = await setup("/popout/agents-grid?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  expect(await screen.findByRole("region", { name: "에이전트 터미널 격자" })).toBeInTheDocument();
  expect(popout.wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(0);
  expect(screen.queryByRole("button", { name: /알림 \d+개/ })).toBeNull();
  expect(document.title).toBe("Devbox");
  popout.view.unmount();
  vi.unstubAllGlobals();
});

test("a browser popout asks the existing main window to navigate and keeps the grid and attention ownership", async () => {
  document.title = "분리 창";
  const requests: unknown[] = [];
  const main = Object.assign(new EventTarget(), {
    name: "",
    location: new URL("/agents?gateway=ws%3A%2F%2Ffixture", location.origin),
    focus: vi.fn(),
  });
  main.addEventListener("devbox://open-main", (event) => {
    event.preventDefault();
    requests.push((event as CustomEvent<unknown>).detail);
  });
  vi.stubGlobal("opener", main);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const { wire, view } = await setup("/popout/agents-grid?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  await screen.findByRole("button", { name: "작업 w 터미널 미리보기" });
  fireEvent.keyDown(window, { code: "KeyJ", ctrlKey: true, shiftKey: true });
  fireEvent.keyDown(window, { code: "Digit2", ctrlKey: true });
  expect(requests).toEqual(["agents.nextWaiting", "go./terminal"]);
  expect(main.focus).toHaveBeenCalledTimes(2);
  expect(window.location.pathname).toBe("/popout/agents-grid");
  expect(window.location.search).toContain("renderer=dom");
  expect(screen.getByRole("button", { name: "작업 w 터미널 미리보기" })).toBeVisible();
  expect(document.title).toBe("분리 창");
  expect(wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(0);
  view.unmount();
  Object.defineProperty(window, "__TAURI_INTERNALS__", {
    value: { metadata: { currentWindow: { label: "popout-agents-grid-main" } } },
    configurable: true,
  });
  try {
    const native = await setup("/agents?gateway=ws%3A%2F%2Ffixture&renderer=dom");
    await screen.findByText("이 화면은 주 창에서 열 수 있습니다");
    expect(screen.queryByRole("navigation", { name: "섹션" })).toBeNull();
    expect(native.wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(0);
    native.view.unmount();
  } finally {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    document.title = "Devbox";
    vi.unstubAllGlobals();
  }
});

test("opening a detail from the popout grid keeps the reusable grid window on its route", async () => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const popup = { closed: false, focus: vi.fn() };
  const open = vi.spyOn(window, "open").mockReturnValue(popup as unknown as Window);
  const { view } = await setup("/popout/agents-grid?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  await userEvent.click(await screen.findByRole("button", { name: "작업 w 터미널 미리보기" }));
  await waitFor(() =>
    expect(open).toHaveBeenCalledWith(
      "/popout/agent/w?gateway=ws%3A%2F%2Ffixture&renderer=dom",
      expect.any(String),
      expect.any(String),
    ),
  );
  expect(window.location.pathname).toBe("/popout/agents-grid");
  expect(screen.getByRole("region", { name: "에이전트 터미널 격자" })).toBeInTheDocument();
  popup.closed = true;
  view.unmount();
  vi.unstubAllGlobals();
});

test("hook connection banner opens agent settings while shared data and attention retain their owners", async () => {
  const { wire } = await setup("/agents?gateway=ws%3A%2F%2Ffixture&renderer=dom");
  const subscription = wire.sent.find((message) => message.topic === "agents.changed")!;
  await act(async () => wire.deliver({ type: "event", subId: subscription.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(2));
  await act(async () =>
    wire.reply("agents.list", { rev: "2", items: [{ ...task("unlinked", "running"), sessionId: null }] }),
  );
  await userEvent.click(await screen.findByRole("button", { name: "연결 확인" }));
  expect(await screen.findByRole("tab", { name: "에이전트", selected: true })).toBeInTheDocument();
  // A pane beside the list: the address stays.
  expect(window.location.pathname).toBe("/agents");
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "page", name: "settings" });
  expect(screen.getByRole("tabpanel", { name: "에이전트" })).toBeInTheDocument();
  expect(window.location.search).toContain("gateway=");
  expect(window.location.search).toContain("renderer=dom");
  expect(wire.sent.filter((message) => message.topic === "agents.changed")).toHaveLength(1);
  expect(wire.sent.filter((message) => message.topic === "agents.attention")).toHaveLength(1);
  expect(wire.requests("agents.list")).toHaveLength(2);
});

test("the attention count has its own row below the agent icon", async () => {
  await setup("/notes?renderer=dom");
  const badge = await screen.findByLabelText("주의가 필요한 에이전트 작업 2개");
  expect(badge.previousElementSibling).toHaveRole("button");
  expect(getComputedStyle(badge).position).not.toBe("absolute");
});
