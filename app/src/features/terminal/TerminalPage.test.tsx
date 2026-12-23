import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { activeSource } from "../../shell/startSource";
import { TooltipProvider, useToasts } from "../../ui";
import { ProjectDataProvider } from "../projects/ProjectData";
import { ProjectSwitcher } from "../projects/ProjectSwitcher";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { useTerminalFocus } from "./focus";
import { PopoutTerminal } from "./PopoutTerminal";
import { showEverything } from "./scope";
import { openTab, projectKey, sessionsIn, setRatio, splitActive, useTerminalLayout } from "./store";
import { TerminalCommands } from "./TerminalCommands";
import { TerminalPage } from "./TerminalPage";
import type { Session } from "./useSessions";

vi.mock("./TerminalView", () => ({
  TerminalView: ({
    id,
    onCwd,
    onBell,
    onClose,
    focusRequest,
  }: {
    id: string;
    onCwd?: (cwd: string) => void;
    onBell?: () => void;
    onClose?: () => void;
    focusRequest?: number;
  }) => (
    <div data-keyscope="terminal" data-testid={`view-${id}`} data-focus-request={focusRequest}>
      <button type="button" onClick={() => onCwd?.(`/cwd/${id}`)}>
        focus {id}
      </button>
      <button type="button" onClick={onBell}>
        bell {id}
      </button>
      <button type="button" onClick={onClose}>
        end {id}
      </button>
    </div>
  ),
}));
export const session = (id: string, projectId: string | null = null): Session => ({
  id,
  projectId,
  title: id,
  cwd: "/fixture",
  command: "bash",
  kind: "shell",
  alive: true,
  createdMs: 1,
});
beforeEach(() => {
  useCurrentProject.getState().set(undefined);
  useTerminalLayout.setState({ byProject: {} });
  useTerminalFocus.setState({ byProject: {}, cwd: {}, bells: {} });
  useToasts.setState({ items: [] });
});
function mount() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <CacheProbe />
      <TooltipProvider>
        <TerminalCommands navigate={() => {}} />
        <TerminalPage />
      </TooltipProvider>
    </RpcProvider>,
  );
  return wire;
}
let cache: QueryClient;
function CacheProbe() {
  cache = useQueryClient();
  return null;
}
async function replyList(wire: ProjectWire, items: Session[]) {
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(0));
  await act(async () => wire.reply("terminal.list", { rev: "1", items }));
}
test("a restored pane waits for a live shell in the list, whatever it is linked to", async () => {
  useTerminalLayout.getState().update("all", (layout) => openTab(openTab(layout, "kept"), "foreign"));
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  expect(screen.queryByText("focus foreign")).not.toBeInTheDocument();
  expect(wire.request("terminal.list").params).toEqual({ projectId: null });
  await replyList(wire, [session("kept"), session("foreign", "p")]);
  expect(await screen.findByText("focus foreign")).toBeVisible();
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(wire.requests("terminal.close")).toHaveLength(0);
});

test("closes panes without ending sessions, and confirms session ending", async () => {
  const wire = mount();
  await replyList(wire, [session("s1")]);
  await userEvent.click(await screen.findByRole("button", { name: /s1.*bash/ }));
  await userEvent.click(screen.getByRole("button", { name: "focus s1" }));
  fireEvent.keyDown(window, { code: "KeyW", ctrlKey: true, shiftKey: true });
  expect(useTerminalLayout.getState().byProject.all?.tabs).toHaveLength(0);
  expect(wire.requests("terminal.close")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: /s1.*bash/ }));
  await userEvent.click(await screen.findByRole("button", { name: "s1 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "터미널 끝내기" }));
  expect(screen.getByRole("dialog")).toHaveTextContent("s1");
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  expect(wire.requests("terminal.close")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "s1 메뉴" })).toHaveFocus());
  await userEvent.click(screen.getByRole("button", { name: "s1 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "터미널 끝내기" }));
  await screen.findByRole("dialog");
  await userEvent.click(screen.getByRole("button", { name: "터미널 끝내기" }));
  await waitFor(() => expect(wire.requests("terminal.close")).toHaveLength(1));
  await act(async () => wire.fail("terminal.close"));
  expect(await screen.findByRole("alert")).toHaveTextContent("끝내지 못했습니다");
  expect(useTerminalLayout.getState().byProject.all?.tabs).toHaveLength(1);
});
test("터미널을 만들지 못하면 오류의 이유를 보인다", async () => {
  const wire = mount();
  await replyList(wire, []);
  fireEvent.keyDown(window, { code: "KeyT", ctrlKey: true, shiftKey: true });
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("terminal.create", -1).id,
      error: { code: "terminal.project_not_found", detail: { id: "gone" } },
    }),
  );
  await waitFor(() => expect(useToasts.getState().items).toHaveLength(1));
  expect(useToasts.getState().items[0]).toMatchObject({
    tone: "danger",
    title: "터미널의 프로젝트를 찾을 수 없습니다.",
    body: "프로젝트를 다시 선택해 주세요.",
  });
});
test("in-flight split captures its project/focused CWD and survives switching projects", async () => {
  useCurrentProject.getState().set("p");
  useTerminalLayout.getState().update(projectKey("p"), (layout) => openTab(layout, "s1"));
  const wire = mount();
  await replyList(wire, [session("s1", "p")]);
  await userEvent.click(await screen.findByRole("button", { name: "focus s1" }));
  fireEvent.keyDown(window, { code: "KeyE", ctrlKey: true, shiftKey: true });
  await waitFor(() => expect(wire.requests("terminal.current_directory")).toHaveLength(1));
  expect(wire.request("terminal.current_directory").params).toEqual({ id: "s1" });
  await act(async () => wire.reply("terminal.current_directory", { path: "/daemon/s1" }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  expect(wire.request("terminal.create").params).toMatchObject({ projectId: "p", cwd: "/daemon/s1" });
  await act(async () => useCurrentProject.getState().set("q"));
  await act(async () => wire.reply("terminal.create", session("s2", "p")));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("s1", "p"), session("s2", "p")] }));
  await waitFor(() =>
    expect(sessionsIn(useTerminalLayout.getState().byProject[projectKey("p")]!.tabs[0]!.root)).toEqual(["s1", "s2"]),
  );
  expect(useTerminalLayout.getState().byProject[projectKey("q")]?.tabs ?? []).toHaveLength(0);
  expect(screen.queryByRole("button", { name: "focus s2" })).not.toBeInTheDocument();
});
test("rename preserves failure input; profiles and zellij choices use actual creation parameters", async () => {
  const wire = mount();
  await replyList(wire, [session("s1")]);
  await waitFor(() => expect(wire.requests("terminal.profiles")).toHaveLength(1));
  await act(async () =>
    wire.reply("terminal.profiles", {
      items: [
        { name: "기본 셸", command: "bash -l" },
        { name: "Python", command: "python3" },
      ],
    }),
  );
  await userEvent.click(screen.getByRole("button", { name: "s1 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "이름 바꾸기" }));
  const input = screen.getByRole("textbox", { name: "s1 이름" });
  await userEvent.clear(input);
  await userEvent.type(input, "renamed");
  await userEvent.keyboard("{Enter}");
  await waitFor(() => expect(wire.requests("terminal.rename")).toHaveLength(1));
  expect(wire.request("terminal.rename").params).toEqual({ id: "s1", title: "renamed" });
  await act(async () => wire.fail("terminal.rename"));
  expect(input).toHaveValue("renamed");
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
  await userEvent.click(screen.getByRole("button", { name: "새 세션 ▾" }));
  expect(await screen.findAllByRole("menuitem", { name: "기본 셸" })).toHaveLength(1);
  await userEvent.click(await screen.findByRole("menuitem", { name: "Python" }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  expect(wire.request("terminal.create").params).toMatchObject({ command: "python3", attachZellij: null });
  await act(async () => wire.reply("terminal.create", session("python")));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("s1"), session("python")] }));
  await userEvent.click(screen.getByRole("button", { name: "새 세션 ▾" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "기존 zellij 세션에 붙기" }));
  await waitFor(() => expect(wire.requests("terminal.zellij_list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.zellij_list", { items: ["existing"] }));
  await userEvent.click(await screen.findByRole("button", { name: "existing" }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(2));
  expect(wire.request("terminal.create", 1).params).toMatchObject({ command: null, attachZellij: "existing" });
});

test("a cancelled pre-create list reply cannot remove the newly opened pane", async () => {
  const wire = mount();
  await replyList(wire, []);
  await screen.findByText("터미널이 없습니다");
  await userEvent.click(screen.getByRole("button", { name: "새 터미널" }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  act(() => {
    void cache.invalidateQueries({ queryKey: ["terminal.list"] });
  });
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  const obsolete = wire.request("terminal.list", 1);
  await act(async () => wire.reply("terminal.create", session("new")));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(3));
  await act(async () => wire.deliver({ type: "response", id: obsolete.id, result: { rev: "1", items: [] } }));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("new")] }));
  expect(await screen.findByRole("button", { name: "focus new" })).toBeVisible();
  expect(sessionsIn(useTerminalLayout.getState().byProject.all!.tabs[0]!.root)).toEqual(["new"]);
});

test("session menu merges an existing session into a split beside the focused pane without RPC calls", async () => {
  useTerminalLayout.getState().update("all", (layout) => openTab(openTab(layout, "s1"), "s2"));
  const wire = mount();
  await replyList(wire, [session("s1"), session("s2")]);
  await userEvent.click(await screen.findByRole("button", { name: "focus s2" }));
  await userEvent.click(screen.getByRole("button", { name: "s1 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "현재 칸 오른쪽으로" }));
  const layout = useTerminalLayout.getState().byProject.all!;
  expect(layout.tabs).toHaveLength(1);
  expect(sessionsIn(layout.tabs[0]!.root)).toEqual(["s2", "s1"]);
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(wire.requests("terminal.close")).toHaveLength(0);
});

const listed = () =>
  [...document.querySelectorAll("[data-terminal-list-session]")].map((row) =>
    row.getAttribute("data-terminal-list-session"),
  );

test("everything lists every shell, unlinked only the unlinked ones, a project only its own", async () => {
  const wire = mount();
  await replyList(wire, [session("free"), session("mine", "a"), session("other", "b")]);
  await screen.findByRole("heading", { name: "전체 터미널" });
  expect(listed()).toEqual(["free", "mine", "other"]);
  await act(async () => useCurrentProject.getState().showUnlinked());
  expect(screen.getByRole("heading", { name: "미연결 터미널" })).toBeVisible();
  expect(listed()).toEqual(["free"]);
  await act(async () => useCurrentProject.getState().set("a"));
  expect(screen.getByRole("heading", { name: "프로젝트 터미널" })).toBeVisible();
  await waitFor(() => expect(listed()).toEqual(["mine"]));
});

test("a row names its project only under everything and shortens the home folder", async () => {
  const wire = mount();
  await replyList(wire, [
    { ...session("free"), cwd: "/home/u", currentPath: "/home/u/work" },
    { ...session("mine", "a"), cwd: "/home/u" },
    { ...session("gone", "removed"), cwd: "/home/user2/x" },
  ]);
  await waitFor(() => expect(wire.requests("system.info")).toHaveLength(1));
  await act(async () => wire.reply("system.info", { homeDir: "/home/u" }));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  const line = await screen.findByText("미연결 · bash · ~/work");
  expect(line).toHaveAttribute("title", "/home/u/work");
  expect(screen.getByText(`${projects[0]!.name} · bash · ~`)).toHaveAttribute("title", "/home/u");
  expect(screen.getByText("프로젝트 확인 불가 · bash · /home/user2/x")).toBeVisible();
  await act(async () => useCurrentProject.getState().showUnlinked());
  expect(screen.getByText("bash · ~/work")).toBeVisible();
});

test("a project list that cannot be read is said so instead of a name", async () => {
  const wire = mount();
  await replyList(wire, [session("mine", "a")]);
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.fail("projects.list"));
  expect(await screen.findByText("프로젝트 확인 불가 · bash · /fixture")).toBeVisible();
});

test("finding by folder and choosing goes to the pane that already shows the shell", async () => {
  useTerminalLayout.getState().update("all", (layout) => openTab(openTab(layout, "web"), "api"));
  const wire = mount();
  await replyList(wire, [
    { ...session("web"), currentPath: "/home/u/Web" },
    { ...session("api"), currentPath: "/srv/api" },
  ]);
  await waitFor(() => expect(wire.requests("system.info")).toHaveLength(1));
  await act(async () => wire.reply("system.info", { homeDir: "/home/u" }));
  const find = screen.getByRole("searchbox", { name: "터미널 목록에서 찾기" });
  for (const text of ["~/web", "/home/u/we", "WEB"]) {
    await userEvent.clear(find);
    await userEvent.type(find, text);
    expect(listed()).toEqual(["web"]);
  }
  await userEvent.click(screen.getByRole("button", { name: /web.*bash/ }));
  const layout = useTerminalLayout.getState().byProject.all!;
  expect(layout.tabs).toHaveLength(2);
  expect(layout.active).toBe(layout.tabs[0]!.id);
  expect(await screen.findByTestId("view-web")).toHaveAttribute("data-focus-request", "1");
  await userEvent.clear(find);
  await userEvent.type(find, "nothing");
  expect(listed()).toEqual([]);
  expect(screen.getByText("일치하는 터미널이 없습니다")).toBeVisible();
});

test("the 257th shell stays open and attaches once the whole list is there", async () => {
  useTerminalLayout.getState().update("all", (layout) => openTab(layout, "s257"));
  const wire = mount();
  const first = Array.from({ length: 256 }, (_, index) => session(`s${index + 1}`));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: first, nextAfterId: "1:s256" }));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  expect(useTerminalLayout.getState().byProject.all!.tabs).toHaveLength(1);
  expect(screen.queryByText("focus s257")).not.toBeInTheDocument();
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("s257")] }));
  expect(await screen.findByText("focus s257")).toBeVisible();
  expect(useTerminalLayout.getState().byProject.all!.tabs).toHaveLength(1);
});

test("a shell linked to another project leaves the list but keeps its pane", async () => {
  useCurrentProject.getState().set("a");
  useTerminalLayout.getState().update(projectKey("a"), (layout) => openTab(layout, "s1"));
  const wire = mount();
  await replyList(wire, [session("s1", "a")]);
  expect(await screen.findByText("focus s1")).toBeVisible();
  act(() => {
    void cache.invalidateQueries({ queryKey: ["terminal.list"] });
  });
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("s1", "b")] }));
  await waitFor(() => expect(listed()).toEqual([]));
  expect(screen.getByText("focus s1")).toBeVisible();
  expect(useTerminalLayout.getState().byProject[projectKey("a")]!.tabs).toHaveLength(1);
});

test("a late or failed list removes no pane", async () => {
  useTerminalLayout.getState().update("all", (layout) => openTab(layout, "kept"));
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  expect(useTerminalLayout.getState().byProject.all!.tabs).toHaveLength(1);
  await act(async () => wire.fail("terminal.list"));
  await screen.findByText("터미널 목록을 확인하지 못했습니다");
  expect(useTerminalLayout.getState().byProject.all!.tabs).toHaveLength(1);
});

const saved = (key: string) => useTerminalLayout.getState().byProject[key]!;
const shells = (key: string) => saved(key).tabs.map((tab) => sessionsIn(tab.root));
/** A project "a" with a split of s1 and s2, the second pane focused. */
function splitInProject() {
  useCurrentProject.getState().set("a");
  useTerminalLayout.getState().update(projectKey("a"), (layout) => {
    const split = splitActive(openTab(layout, "s1"), "s1", "s2", "column");
    return setRatio(split, split.active!, [], 0.3);
  });
  useTerminalFocus.getState().focus(projectKey("a"), "s2");
}
const both = [session("s1", "a"), session("s2", "a")];

test("leaving a project for everything keeps the same panes, ratio and focus", async () => {
  splitInProject();
  const wire = mount();
  await replyList(wire, both);
  const views = [await screen.findByTestId("view-s1"), screen.getByTestId("view-s2")];
  const before = saved(projectKey("a")).tabs[0]!;
  await act(async () => showEverything());
  expect(screen.getByRole("heading", { name: "전체 터미널" })).toBeVisible();
  expect(screen.getByTestId("view-s1")).toBe(views[0]);
  expect(screen.getByTestId("view-s2")).toBe(views[1]);
  expect(saved("all").tabs).toEqual([before]);
  expect(useTerminalFocus.getState().byProject.all).toBe("s2");
});

test("a tab of the same shell already in everything is not doubled", async () => {
  useTerminalLayout.getState().update("all", (layout) => openTab(openTab(layout, "s1"), "s3"));
  useCurrentProject.getState().set("a");
  useTerminalLayout.getState().update(projectKey("a"), (layout) => openTab(layout, "s1"));
  await act(async () => showEverything());
  expect(shells("all")).toEqual([["s1"], ["s3"]]);
  expect(saved("all").active).toBe(saved("all").tabs[0]!.id);
});

test("a split made in everything survives a visit to the project and back", async () => {
  useCurrentProject.getState().set("a");
  useTerminalLayout.getState().update(projectKey("a"), (layout) => openTab(layout, "s1"));
  await act(async () => showEverything());
  useTerminalLayout.getState().update("all", (layout) => splitActive(layout, "s1", "s9", "row"));
  const split = saved("all").tabs;
  await act(async () => useCurrentProject.getState().set("a"));
  await act(async () => showEverything());
  expect(saved("all").tabs).toBe(split);
  expect(useTerminalFocus.getState().byProject.all).toBe("s1");
});

test("everything chosen while everything is shown changes nothing", async () => {
  useTerminalLayout.getState().update("all", (layout) => openTab(layout, "s1"));
  const before = useTerminalLayout.getState().byProject;
  await act(async () => showEverything());
  expect(useTerminalLayout.getState().byProject).toBe(before);
  expect(useTerminalFocus.getState().byProject).toEqual({});
});

test("the switcher's 전체 row carries the tab of the unlinked scope", async () => {
  useCurrentProject.getState().showUnlinked();
  useTerminalLayout.getState().update("none", (layout) => openTab(layout, "s1"));
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectSwitcher open onOpenChange={() => {}} />
    </RpcProvider>,
  );
  await userEvent.click(await screen.findByRole("button", { name: /^전체/ }));
  expect(useCurrentProject.getState()).toMatchObject({ id: undefined, unlinked: false });
  expect(shells("all")).toEqual([["s1"]]);
});

test("removing the current project keeps the unlinked shells' tab in everything", async () => {
  splitInProject();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectSwitcher open onOpenChange={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await userEvent.click(await screen.findByRole("button", { name: "devbox 제거" }));
  await userEvent.click(screen.getByRole("button", { name: "프로젝트 제거" }));
  await waitFor(() => expect(wire.requests("projects.remove")).toHaveLength(1));
  await act(async () => wire.reply("projects.remove", { rev: "2" }));
  await waitFor(() => expect(useCurrentProject.getState().id).toBeUndefined());
  expect(shells("all")).toEqual([["s1", "s2"]]);
});

test("a project gone from the list leaves its tab in everything", async () => {
  splitInProject();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>{null}</ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: [projects[1]] }));
  await waitFor(() => expect(useCurrentProject.getState().id).toBeUndefined());
  expect(shells("all")).toEqual([["s1", "s2"]]);
  expect(useTerminalFocus.getState().byProject.all).toBe("s2");
});

test("a popout leaves the project without writing the saved layouts", async () => {
  splitInProject();
  const stored = localStorage.getItem("devbox.terminalLayout");
  window.name = "popout-terminal-s1";
  try {
    await act(async () => showEverything());
  } finally {
    window.name = "";
  }
  expect(useCurrentProject.getState().id).toBeUndefined();
  expect(localStorage.getItem("devbox.terminalLayout")).toBe(stored);
  expect(useTerminalLayout.getState().byProject.all).toBeUndefined();
});

test("a scope change during a pending or failed refetch removes no pane", async () => {
  useTerminalLayout.getState().update(projectKey("a"), (layout) => openTab(layout, "new"));
  const wire = mount();
  await replyList(wire, [session("old")]);
  act(() => {
    void cache.invalidateQueries({ queryKey: ["terminal.list"] });
  });
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => useCurrentProject.getState().set("a"));
  expect(shells(projectKey("a"))).toEqual([["new"]]);
  await act(async () => wire.fail("terminal.list"));
  await waitFor(() => expect(cache.getQueryState(["terminal.list", { projectId: null }])?.status).toBe("error"));
  expect(shells(projectKey("a"))).toEqual([["new"]]);
});
test("the focused pane, else the first one, is where a new shell starts from", async () => {
  useTerminalLayout.getState().update("all", (layout) => splitActive(openTab(layout, "left"), "left", "right", "row"));
  const wire = mount();
  // A restored pane that the list has not confirmed is not shown yet.
  expect(activeSource()).toBeUndefined();
  await replyList(wire, [session("left"), session("right")]);
  await screen.findByText("focus left");
  expect(activeSource()).toEqual({ kind: "terminal", id: "left" });
  act(() => useTerminalFocus.getState().focus("all", "right"));
  expect(activeSource()).toEqual({ kind: "terminal", id: "right" });
});
test("a terminal popout offers its shell until that shell ends", async () => {
  const router = buildRouter(
    {
      frame: () => null,
      pages: {},
      settings: () => null,
      popouts: [{ path: "/popout/terminal/$id", component: PopoutTerminal }],
    },
    createMemoryHistory({ initialEntries: ["/popout/terminal/s1"] }),
  );
  render(
    <RpcProvider client={new ProjectWire().client}>
      <RouterProvider router={router} />
    </RpcProvider>,
  );
  await screen.findByText("focus s1");
  expect(activeSource()).toEqual({ kind: "terminal", id: "s1" });
  await userEvent.click(screen.getByRole("button", { name: "end s1" }));
  expect(activeSource()).toBeUndefined();
});
