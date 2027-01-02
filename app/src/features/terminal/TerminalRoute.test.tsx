import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider, useToasts } from "../../ui";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { useBells } from "./focus";
import { NewTerminalControls } from "./NewTerminalControls";
import { TerminalCommands } from "./TerminalCommands";
import s from "./TerminalPage.module.css";
import { openShell, openShells, ShellScreen, shellKey } from "./test-shells";
import type { Session } from "./useSessions";

vi.mock("./TerminalView", () => ({
  TerminalView: ({ id, focusRequest }: { id: string; focusRequest?: number }) => (
    <div data-testid={`view-${id}`} data-focus-request={focusRequest}>
      view {id}
    </div>
  ),
}));

const session = (id: string, projectId: string | null = null): Session => ({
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
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.getState().set(undefined);
  useBells.setState({ bells: {} });
  useToasts.setState({ items: [] });
});
function mount() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <TerminalCommands />
        <NewTerminalControls />
        <ShellScreen />
      </TooltipProvider>
    </RpcProvider>,
  );
  return wire;
}
async function replyList(wire: ProjectWire, items: Session[]) {
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(0));
  await act(async () => wire.reply("terminal.list", { rev: "1", items }));
  if (items.length) await screen.findByRole("button", { name: `${items[0]!.title} 메뉴` });
}
const row = (name: string) => screen.getByRole("button", { name: new RegExp(`${name}.*bash`) });
const openMenu = (name: string) => userEvent.click(screen.getByRole("button", { name: `${name} 메뉴` }));
const pick = async (name: string) => userEvent.click(await screen.findByRole("menuitem", { name }));
const listed = () =>
  [...document.querySelectorAll("[data-terminal-list-session]")].map((item) =>
    item.getAttribute("data-terminal-list-session"),
  );
/** The second line of a row, which is split into the program and the folder. */
const wholeLine = (text: string) => (_: string, element: Element | null) =>
  !!element?.hasAttribute("title") && element.textContent === text;
const active = () => activePane(useWorkbench.getState().layout);

test("a row opens a lasting tab with the focus and marks the shell of the active pane", async () => {
  const wire = mount();
  await replyList(wire, [session("s1"), session("s2")]);
  await userEvent.click(row("s1"));
  expect(useWorkbench.getState().layout.tabs[0]!.preview).toBeUndefined();
  expect(screen.getByTestId("view-s1")).toHaveAttribute("data-focus-request");
  expect(row("s1")).toHaveAttribute("aria-current", "true");
  await userEvent.click(row("s2"));
  expect(openShells()).toEqual([["s1"], ["s2"]]);
  expect(row("s2")).toHaveAttribute("aria-current", "true");
  expect(row("s1")).not.toHaveAttribute("aria-current");
});

test("the menu of a row puts its shell beside the active pane without an RPC call", async () => {
  openShell("s1");
  openShell("s2");
  const wire = mount();
  await replyList(wire, [session("s1"), session("s2")]);
  await openMenu("s1");
  const items = (await screen.findAllByRole("menuitem")).map((item) => item.textContent);
  expect(items).toEqual([
    "이름 바꾸기",
    "프로젝트 연결 바꾸기…",
    "이 폴더 보기",
    "자원 상세",
    "새 탭에서 열기",
    "현재 칸 오른쪽으로",
    "현재 칸 아래로",
    "새 창으로",
    "터미널 끝내기",
  ]);
  await pick("현재 칸 오른쪽으로");
  expect(openShells()).toEqual([["s2", "s1"]]);
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(wire.requests("terminal.close")).toHaveLength(0);
});

test("resource details read the selected shell without switching to its tab", async () => {
  openShell("s2");
  const wire = mount();
  await replyList(wire, [session("s1"), session("s2")]);
  await openMenu("s1");
  expect(wire.requests("observe.task_resources")).toHaveLength(0);
  await pick("자원 상세");
  const dialog = await screen.findByRole("dialog", { name: "자원 상세" });
  expect(dialog).toHaveTextContent("터미널 · s1");
  await waitFor(() => expect(wire.requests("observe.task_resources")).toHaveLength(1));
  expect(wire.request("observe.task_resources").params).toEqual({ kind: "terminal", id: "s1" });
  await userEvent.click(screen.getByRole("button", { name: "자원 상세 닫기" }));
  await waitFor(() => expect(dialog).not.toBeInTheDocument());
  expect(openShells()).toEqual([["s2"]]);
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(wire.requests("terminal.close")).toHaveLength(0);
});

test("closing a pane ends no shell, and ending a shell asks first and then closes its pane", async () => {
  const wire = mount();
  await replyList(wire, [session("s1")]);
  await userEvent.click(row("s1"));
  fireEvent.keyDown(window, { code: "KeyW", ctrlKey: true, shiftKey: true });
  await waitFor(() => expect(openShells()).toEqual([]));
  expect(wire.requests("terminal.close")).toHaveLength(0);
  await userEvent.click(row("s1"));
  await openMenu("s1");
  await pick("터미널 끝내기");
  expect(screen.getByRole("dialog")).toHaveTextContent("s1");
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  expect(wire.requests("terminal.close")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "s1 메뉴" })).toHaveFocus());
  await openMenu("s1");
  await pick("터미널 끝내기");
  await userEvent.click(await screen.findByRole("button", { name: "터미널 끝내기" }));
  await waitFor(() => expect(wire.requests("terminal.close")).toHaveLength(1));
  await act(async () => wire.fail("terminal.close"));
  expect(await screen.findByRole("alert")).toHaveTextContent("끝내지 못했습니다");
  expect(openShells()).toEqual([["s1"]]);
  await openMenu("s1");
  await pick("터미널 끝내기");
  await userEvent.click(await screen.findByRole("button", { name: "터미널 끝내기" }));
  await waitFor(() => expect(wire.requests("terminal.close")).toHaveLength(2));
  await act(async () => wire.reply("terminal.close", {}));
  await waitFor(() => expect(openShells()).toEqual([]));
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

test("rename preserves failure input", async () => {
  const wire = mount();
  await replyList(wire, [session("s1")]);
  await openMenu("s1");
  await pick("이름 바꾸기");
  const input = screen.getByRole("textbox", { name: "s1 이름" });
  await userEvent.clear(input);
  await userEvent.type(input, "renamed");
  await userEvent.keyboard("{Enter}");
  await waitFor(() => expect(wire.requests("terminal.rename")).toHaveLength(1));
  expect(wire.request("terminal.rename").params).toEqual({ id: "s1", title: "renamed" });
  await act(async () => wire.fail("terminal.rename"));
  expect(input).toHaveValue("renamed");
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
});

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
  const line = await screen.findByText(wholeLine("미연결 · bash · ~/work"));
  expect(line).toHaveAttribute("title", "/home/u/work");
  expect(screen.getByText(wholeLine(`${projects[0]!.name} · bash · ~`))).toHaveAttribute("title", "/home/u");
  expect(screen.getByText(wholeLine("프로젝트 확인 불가 · bash · /home/user2/x"))).toBeVisible();
  await act(async () => useCurrentProject.getState().showUnlinked());
  expect(screen.getByText(wholeLine("bash · ~/work"))).toBeVisible();
});

test("a long folder is its own part of the row's line, and the button still says all of it", async () => {
  const folder = "/home/u/projects/devbox-wt/feat-a";
  const wire = mount();
  await replyList(wire, [{ ...session("free"), currentPath: folder }]);
  const line = await screen.findByText(wholeLine(`미연결 · bash · ${folder}`));
  const path = line.querySelector("bdi");
  expect(path).toHaveTextContent(folder);
  expect(path).toHaveAttribute("dir", "ltr");
  expect(s.folder).toBeTruthy();
  expect(path?.parentElement).toHaveClass(s.folder!);
  // jsdom drops the space at the end of the first part; a browser keeps it.
  const name = /free.*미연결 · bash · ?\/home\/u\/projects\/devbox-wt\/feat-a/;
  expect(screen.getByRole("button", { name })).toBeVisible();
});

test("a project list that cannot be read is said so instead of a name", async () => {
  const wire = mount();
  await replyList(wire, [session("mine", "a")]);
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.fail("projects.list"));
  expect(await screen.findByText(wholeLine("프로젝트 확인 불가 · bash · /fixture"))).toBeVisible();
});

test("finding by folder and choosing goes to the pane that already shows the shell", async () => {
  openShell("web");
  openShell("api");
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
  await userEvent.click(row("web"));
  expect(openShells()).toEqual([["web"], ["api"]]);
  expect(active()).toEqual({ kind: "terminal", id: "web" });
  expect(await screen.findByTestId("view-web")).toHaveAttribute("data-focus-request");
  await userEvent.clear(find);
  await userEvent.type(find, "nothing");
  expect(listed()).toEqual([]);
  expect(screen.getByText("일치하는 터미널이 없습니다")).toBeVisible();
});

test("the tab of a shell carries its title and its bell until its pane is the active one", async () => {
  openShell("s1");
  openShell("s2", "right", "s1");
  const wire = mount();
  await replyList(wire, [session("s1"), session("s2")]);
  expect(await screen.findByRole("tab", { name: /^s1 \+1/ })).toBeVisible();
  act(() => useBells.getState().ring("s1"));
  expect(screen.getByRole("tab", { name: /터미널 벨/ })).toBeVisible();
  act(() => screen.getByRole("region", { name: "s1" }).focus());
  expect(active()).toEqual({ kind: "terminal", id: "s1" });
  expect(useBells.getState().bells).toEqual({});
  expect(screen.queryByRole("tab", { name: /터미널 벨/ })).not.toBeInTheDocument();
  expect(shellKey("s1")).toBe("terminal:s1");
});
