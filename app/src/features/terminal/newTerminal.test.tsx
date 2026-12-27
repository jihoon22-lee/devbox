import { timeoutManager } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useRef } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useCommands } from "../../shell/commands";
import { receiveMainNavigation } from "../../shell/openMain";
import { useStartArea, useStartSource } from "../../shell/startSource";
import { TooltipProvider, useToasts } from "../../ui";
import { KINDS } from "../../workbench/kinds";
import { activePane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { chooseNewTerminalFolder, openNewTerminal, useNewTerminal } from "./newTerminal";
import { openPopout } from "./popout";
import { openLaunched } from "./shellPanes";
import { TerminalCommands } from "./TerminalCommands";
import { openShell, openShells, ShellScreen, shell } from "./test-shells";
import type { Session } from "./useSessions";

vi.mock("./popout", () => ({ openPopout: vi.fn(async () => {}) }));
vi.mock("./TerminalView", () => ({
  TerminalView: ({ id, focusRequest, mayFocus }: { id: string; focusRequest?: number; mayFocus?: () => boolean }) => {
    const input = useRef<HTMLTextAreaElement>(null);
    const may = useRef(mayFocus);
    may.current = mayFocus;
    useEffect(() => {
      if (focusRequest !== undefined && (may.current?.() ?? true)) input.current?.focus();
    }, [focusRequest]);
    return <textarea ref={input} aria-label={`view ${id}`} />;
  },
}));

const session = (id: string, over: Partial<Session> = {}): Session => ({
  id,
  projectId: null,
  title: id,
  cwd: "/fixture",
  command: "bash",
  kind: "shell",
  alive: true,
  createdMs: 1,
  ...over,
});
// A toast leaves the store after five seconds, so tests that move the clock read this record.
const said: { title: string; body?: string }[] = [];
useToasts.subscribe((state, previous) => said.push(...state.items.filter((item) => !previous.items.includes(item))));
beforeEach(() => {
  useCurrentProject.getState().set(undefined);
  resetWorkbench();
  localStorage.clear();
  useToasts.setState({ items: [] });
  said.length = 0;
});
afterEach(() => vi.useRealTimers());

function BottomArea() {
  useStartArea("/terminal");
  useStartSource("bottom", { kind: "terminal", id: "under" });
  return <button type="button" data-start-area="bottom" aria-label="bottom area" />;
}
function mount({ page = false, bottom = false } = {}) {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <TerminalCommands />
        {bottom && <BottomArea />}
        {page && <ShellScreen />}
      </TooltipProvider>
    </RpcProvider>,
  );
  return { wire, view };
}
async function connected() {
  const mounted = mount();
  await waitFor(() => expect(mounted.wire.requests("hello").length + mounted.wire.sent.length).toBeGreaterThan(0));
  await act(async () => {});
  return mounted;
}
const sent = (wire: ProjectWire, method: string, count = 1) =>
  waitFor(() => expect(wire.requests(method)).toHaveLength(count));
async function reply(wire: ProjectWire, method: string, result: unknown) {
  await act(async () => wire.reply(method, result));
}
async function refuse(wire: ProjectWire, method: string, code: string, detail: unknown) {
  await act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code, detail } }));
}
async function listed(wire: ProjectWire, items: Session[], rev = "1", count = 1) {
  await sent(wire, "terminal.list", count);
  await reply(wire, "terminal.list", { rev, items });
}
function open(...args: Parameters<typeof openNewTerminal>) {
  let result!: Promise<boolean>;
  act(() => {
    result = openNewTerminal(...args);
  });
  return result;
}
/** The shells of each tab. */
const shells = openShells;
const active = () => activePane(useWorkbench.getState().layout);
const created = (wire: ProjectWire, index = 0) => wire.request("terminal.create", index).params;

test("with no project the shell starts at home and opens a focused tab", async () => {
  const { wire } = await connected();
  const done = open();
  await sent(wire, "terminal.create");
  expect(created(wire)).toEqual({ projectId: null, cwd: null, title: null, command: null, attachZellij: null });
  await reply(wire, "terminal.create", session("n"));
  await expect(done).resolves.toBe(true);
  expect(shells()).toEqual([["n"]]);
  expect(useWorkbench.getState().focus?.key).toBe("terminal:n");
});

test("a project scope with no active shell links the project and leaves the folder to the daemon", async () => {
  useCurrentProject.getState().set("a");
  const { wire } = await connected();
  void open();
  await sent(wire, "terminal.create");
  expect(created(wire)).toMatchObject({ projectId: "a", cwd: null });
});

test("the active shell's folder is asked of the daemon and used as it is", async () => {
  useCurrentProject.getState().set("a");
  const { wire } = await connected();
  void open({ source: { kind: "terminal", id: "s1" } });
  await sent(wire, "terminal.current_directory");
  expect(wire.request("terminal.current_directory").params).toEqual({ id: "s1" });
  expect(wire.requests("terminal.create")).toHaveLength(0);
  await reply(wire, "terminal.current_directory", { path: "/srv/한글 폴더/$x 'q';" });
  await sent(wire, "terminal.create");
  expect(created(wire)).toMatchObject({ projectId: "a", cwd: "/srv/한글 폴더/$x 'q';" });
});

test("a split opens where the split pane is even while the bottom terminal has the focus", async () => {
  // Count the initial and post-create reads independently of periodic refreshes.
  vi.spyOn(timeoutManager, "setInterval").mockReturnValue(0);
  openShell("s1");
  const { wire } = mount({ page: true, bottom: true });
  await listed(wire, [session("s1"), session("under")]);
  await screen.findByRole("textbox", { name: "view s1" });
  act(() => screen.getByRole("button", { name: "bottom area" }).focus());
  fireEvent.keyDown(window, { code: "KeyE", ctrlKey: true, shiftKey: true });
  await sent(wire, "terminal.current_directory");
  expect(wire.request("terminal.current_directory").params).toEqual({ id: "s1" });
  await reply(wire, "terminal.current_directory", { path: "/split" });
  await sent(wire, "terminal.create");
  expect(created(wire)).toMatchObject({ cwd: "/split" });
  await reply(wire, "terminal.create", session("s2"));
  await listed(wire, [session("s1"), session("s2"), session("under")], "2", 2);
  await waitFor(() => expect(shells()).toEqual([["s1", "s2"]]));
  expect(active()).toEqual(shell("s2"));
});

test("home is unlinked in a project's scope and its tab stays after the list is read again", async () => {
  useCurrentProject.getState().set("a");
  const { wire } = mount({ page: true });
  await listed(wire, []);
  void open({ at: "home", source: { kind: "terminal", id: "s1" } });
  await sent(wire, "terminal.create");
  expect(wire.requests("terminal.current_directory")).toHaveLength(0);
  expect(created(wire)).toMatchObject({ projectId: null, cwd: null });
  await reply(wire, "terminal.create", session("h"));
  await listed(wire, [session("h")], "2", 2);
  await waitFor(() => expect(screen.getByRole("textbox", { name: "view h" })).toBeVisible());
  expect(shells()).toEqual([["h"]]);
});

test("attaching zellij asks for no folder", async () => {
  const { wire } = await connected();
  void open({ attachZellij: "work", source: { kind: "terminal", id: "s1" } });
  await sent(wire, "terminal.create");
  expect(wire.requests("terminal.current_directory")).toHaveLength(0);
  expect(created(wire)).toMatchObject({ cwd: null, attachZellij: "work" });
});

/** A split of s1 with a profile, refused by the folder lookup. */
async function refusedSplit(code: string, detail: unknown) {
  openShell("s1");
  const { wire } = mount({ page: true });
  await listed(wire, [session("s1", { currentPath: "/last/here" })]);
  await screen.findByRole("textbox", { name: "view s1" });
  void open({ place: "right", beside: "terminal:s1", command: "python3", label: "Python" });
  await sent(wire, "terminal.current_directory");
  await refuse(wire, "terminal.current_directory", code, detail);
  const dialog = await screen.findByRole("dialog", { name: "폴더 다시 선택" });
  expect(wire.requests("terminal.create")).toHaveLength(0);
  return { wire, dialog };
}
async function pickProjectFolder(wire: ProjectWire) {
  await sent(wire, "system.info");
  await reply(wire, "system.info", { homeDir: "/home/u" });
  await sent(wire, "projects.list");
  await reply(wire, "projects.list", { rev: "1", items: projects });
  expect(await screen.findByRole("button", { name: "/home/u" })).toBeVisible();
  expect(await screen.findByRole("button", { name: "/fixture/family" })).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "/fixture/devbox" }));
  await userEvent.click(screen.getByRole("button", { name: "새 터미널 열기" }));
  await sent(wire, "terminal.create");
  expect(created(wire)).toMatchObject({ cwd: "/fixture/devbox", command: "python3" });
  await reply(wire, "terminal.create", session("s2"));
}

test("a folder that is gone asks again and then splits the pane it was pressed on", async () => {
  vi.spyOn(timeoutManager, "setInterval").mockReturnValue(0);
  const { wire, dialog } = await refusedSplit("terminal.cwd_invalid", { path: "/removed" });
  expect(dialog).toHaveTextContent("마지막 경로: /removed");
  // The dialog read the list once more when it opened.
  await listed(wire, [session("s1")], "1", 2);
  await pickProjectFolder(wire);
  await listed(wire, [session("s1"), session("s2")], "2", 3);
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  await waitFor(() => expect(shells()).toEqual([["s1", "s2"]]));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "view s2" })).toHaveFocus());
  expect(active()).toEqual(shell("s2"));
});

test("a source shell that ended asks for the folder and opens the request as a tab of its own", async () => {
  const { wire, dialog } = await refusedSplit("terminal.not_found", { id: "s1" });
  expect(dialog).toHaveTextContent("터미널을 찾을 수 없습니다.");
  expect(dialog).toHaveTextContent("마지막 경로: /last/here");
  expect(screen.getByRole("textbox", { name: "폴더" })).toHaveValue("/last/here");
  await listed(wire, [session("s1", { alive: false })], "1", 2);
  await waitFor(() => expect(shells()).toEqual([]));
  // The body with no tab reads the shells for its first screen.
  await listed(wire, [session("s1", { alive: false })], "1", 3);
  await pickProjectFolder(wire);
  await listed(wire, [session("s1", { alive: false }), session("s2")], "2", 4);
  await waitFor(() => expect(shells()).toEqual([["s2"]]));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "view s2" })).toHaveFocus());
});

test("a removed folder that tmux cannot name starts the dialog at the shell's folder and shows no empty path", async () => {
  openShell("s1");
  const { wire } = mount({ page: true });
  await listed(wire, [session("s1", { cwd: "/started" })]);
  await screen.findByRole("textbox", { name: "view s1" });
  void open();
  await sent(wire, "terminal.current_directory");
  await refuse(wire, "terminal.current_directory", "terminal.cwd_invalid", { path: "" });
  const dialog = await screen.findByRole("dialog", { name: "폴더 다시 선택" });
  expect(dialog).not.toHaveTextContent("마지막 경로");
  expect(screen.getByRole("textbox", { name: "폴더" })).toHaveValue("/started");
  expect(wire.requests("terminal.create")).toHaveLength(0);
});

test("a folder the daemon refuses creates no shell and opens the dialog, which reports a second refusal", async () => {
  const { wire } = await connected();
  void open({ source: { kind: "folder", path: "/gone" } });
  await sent(wire, "terminal.create");
  expect(created(wire)).toMatchObject({ cwd: "/gone" });
  await refuse(wire, "terminal.create", "terminal.cwd_invalid", { path: "/gone" });
  const dialog = await screen.findByRole("dialog", { name: "폴더 다시 선택" });
  expect(dialog).toHaveTextContent("터미널 시작 폴더를 열 수 없습니다.");
  expect(dialog).toHaveTextContent("마지막 경로: /gone");
  expect(shells()).toEqual([]);
  await userEvent.click(screen.getByRole("button", { name: "새 터미널 열기" }));
  await sent(wire, "terminal.create", 2);
  await refuse(wire, "terminal.create", "terminal.cwd_invalid", { path: "/gone" });
  expect(await screen.findByRole("alert")).toHaveTextContent("터미널 시작 폴더를 열 수 없습니다.");
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  expect(useToasts.getState().items).toEqual([]);
});

test("a home path is sent absolute and a relative path is not sent", async () => {
  const { wire } = await connected();
  act(() => chooseNewTerminalFolder());
  const input = await screen.findByRole("textbox", { name: "폴더" });
  expect(screen.getByRole("dialog", { name: "폴더 선택" })).toBeVisible();
  expect(input).toHaveValue("~");
  await userEvent.clear(input);
  await userEvent.type(input, "work/x{Enter}");
  expect(await screen.findByRole("alert")).toHaveTextContent("~로 시작하는");
  expect(wire.requests("terminal.create")).toHaveLength(0);
  await userEvent.clear(input);
  await userEvent.type(input, "~/x{Enter}");
  await waitFor(() => expect(wire.requests("system.info").length).toBeGreaterThan(1));
  await reply(wire, "system.info", { homeDir: "/home/u" });
  await sent(wire, "terminal.create");
  expect(created(wire)).toMatchObject({ cwd: "/home/u/x" });
});

test("the folder chooser starts at the active shell's current folder", async () => {
  openShell("s1");
  const { wire } = mount({ page: true });
  await listed(wire, [session("s1", { currentPath: "/now" })]);
  await screen.findByRole("textbox", { name: "view s1" });
  act(() => chooseNewTerminalFolder());
  expect(await screen.findByRole("textbox", { name: "폴더" })).toHaveValue("/now");
});

test("pressing twice sends one creation", async () => {
  const { wire } = await connected();
  void open();
  await expect(open()).resolves.toBe(false);
  await sent(wire, "terminal.create");
});

test("pressing again after a lost reply sends the same request ID", async () => {
  const { wire } = await connected();
  const first = open();
  await sent(wire, "terminal.create");
  await act(async () => wire.close());
  await expect(first).resolves.toBe(false);
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  void open();
  await sent(wire, "terminal.create", 2);
  expect(wire.request("terminal.create", 1).clientRequestId).toBe(wire.request("terminal.create", 0).clientRequestId);
});

test.each([undefined, { kind: "terminal" as const, id: "s1" }])(
  "while disconnected it reports the connection, asks for no folder and creates nothing later (%o)",
  async (source) => {
    const { wire } = await connected();
    await act(async () => wire.close());
    await expect(open({ source })).resolves.toBe(false);
    expect(useToasts.getState().items[0]?.title).toContain("연결이 끊겨");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    await act(async () => wire.connect());
    await waitFor(() => expect(wire.client.state).toBe("ready"));
    expect(wire.requests("terminal.create")).toHaveLength(0);
    expect(wire.requests("terminal.current_directory")).toHaveLength(0);
  },
);

test("a scope change during creation keeps the project of the press and the focus", async () => {
  useCurrentProject.getState().set("a");
  const { wire } = await connected();
  const done = open({ source: { kind: "terminal", id: "s1" } });
  await sent(wire, "terminal.current_directory");
  act(() => useCurrentProject.getState().set("b"));
  await reply(wire, "terminal.current_directory", { path: "/here" });
  await sent(wire, "terminal.create");
  expect(created(wire)).toMatchObject({ projectId: "a" });
  await reply(wire, "terminal.create", session("n", { projectId: "a" }));
  await done;
  expect(shells()).toEqual([["n"]]);
  expect(useWorkbench.getState().focus?.key).toBe("terminal:n");
});

test("opening a note while the shell is made puts the new tab behind and leaves the focus", async () => {
  const { wire } = await connected();
  const done = open();
  await sent(wire, "terminal.create");
  act(() => void openTarget({ kind: "document", root: "vault", path: "a.md" }, { place: "preview", show: "visible" }));
  const shown = useWorkbench.getState().layout.active;
  await reply(wire, "terminal.create", session("n"));
  await done;
  expect(useWorkbench.getState().layout.tabs).toHaveLength(2);
  expect(useWorkbench.getState().layout.active).toBe(shown);
  expect(useWorkbench.getState().focus).toBeUndefined();
});

test("the pane menu's split opens a shell in the folder of that shell", async () => {
  openShell("s1");
  const { wire } = await connected();
  act(() => KINDS.terminal!.split!({ kind: "terminal", id: "s1" }, "down"));
  await sent(wire, "terminal.current_directory");
  expect(wire.request("terminal.current_directory").params).toEqual({ id: "s1" });
  await reply(wire, "terminal.current_directory", { path: "/here" });
  await sent(wire, "terminal.create");
  await reply(wire, "terminal.create", session("s2"));
  await waitFor(() => expect(shells()).toEqual([["s1", "s2"]]));
  expect(useWorkbench.getState().layout.tabs[0]!.root).toMatchObject({ dir: "column" });
});

const advance = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));
const ended = session("n", { alive: false });

/** A profile shell, on the fake clock from before its watch starts. */
async function launch(request: Parameters<typeof openNewTerminal>[0] = { command: "run", label: "프로필" }) {
  const { wire } = await connected();
  vi.useFakeTimers({ shouldAdvanceTime: true });
  void open(request);
  await sent(wire, "terminal.create");
  await reply(wire, "terminal.create", session("n"));
  return wire;
}
/** The reads at about 0, 2 and 4 seconds find the shell running; then the deadline reads once more. */
async function runToDeadline(wire: ProjectWire) {
  await listed(wire, [session("n")], "2");
  for (const count of [2, 3]) {
    await advance(2000);
    await listed(wire, [session("n")], "2", count);
  }
  await advance(1100);
  await sent(wire, "terminal.list", 4);
}

test.each([
  [{ command: "false", label: "깨진 프로필" }, "깨진 프로필"],
  [{ attachZellij: "old" }, "old"],
])("a shell that ends at once is named and leaves no tab (%o)", async (request, name) => {
  const wire = await launch(request);
  await listed(wire, [ended], "2");
  await waitFor(() => expect(said).toHaveLength(1));
  expect(said[0]).toMatchObject({ title: "시작하자마자 끝났습니다", body: name });
  expect(shells()).toEqual([]);
});

test("a shell that ends between the last poll and the deadline is named", async () => {
  const wire = await launch();
  await runToDeadline(wire);
  await reply(wire, "terminal.list", { rev: "2", items: [ended] });
  await waitFor(() => expect(said).toHaveLength(1));
  expect(shells()).toEqual([]);
});

test("a shell that ends after the deadline is not reported as a failed start", async () => {
  const wire = await launch();
  await runToDeadline(wire);
  await reply(wire, "terminal.list", { rev: "2", items: [session("n")] });
  // A count from here: a slow machine adds a poll to the reads before the deadline.
  const reads = wire.requests("terminal.list").length;
  await advance(4000);
  // The watch is over: nothing reads the list that would now say the shell ended.
  expect(wire.requests("terminal.list")).toHaveLength(reads);
  expect(said).toEqual([]);
  expect(shells()).toEqual([["n"]]);
});

test("a last read that fails says nothing", async () => {
  const wire = await launch();
  await runToDeadline(wire);
  await act(async () => wire.fail("terminal.list"));
  await advance(4000);
  expect(said).toEqual([]);
  expect(shells()).toEqual([["n"]]);
});

test("a lost connection at the deadline says nothing", async () => {
  const wire = await launch();
  await listed(wire, [session("n")], "2");
  await act(async () => wire.close());
  await advance(5100);
  // The client stayed away: nothing was read after the close.
  expect(wire.requests("terminal.list")).toHaveLength(1);
  expect(said).toEqual([]);
  expect(shells()).toEqual([["n"]]);
});

test("a shell the user closes within five seconds is not a failed start", async () => {
  const { wire } = mount({ page: true });
  await listed(wire, []);
  vi.useFakeTimers({ shouldAdvanceTime: true });
  void open({ command: "run", label: "프로필" });
  await sent(wire, "terminal.create");
  await reply(wire, "terminal.create", session("n"));
  await listed(wire, [session("n")], "2", 2);
  await userEvent.click(await screen.findByRole("button", { name: "n 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "터미널 끝내기" }));
  await userEvent.click(await screen.findByRole("button", { name: "터미널 끝내기" }));
  await sent(wire, "terminal.close");
  const reads = wire.requests("terminal.list").length;
  await reply(wire, "terminal.close", {});
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(reads));
  await reply(wire, "terminal.list", { rev: "3", items: [] });
  await advance(5100);
  await act(async () => wire.reply("terminal.list", { rev: "3", items: [] }));
  await advance(100);
  expect(said).toEqual([]);
  expect(shells()).toEqual([]);
});

test("Ctrl+Shift+T and the palette open terminals from any screen", async () => {
  const { wire } = await connected();
  const commands = () => useCommands.getState().list();
  expect(commands().map((command) => command.label)).toEqual(
    expect.arrayContaining(["새 터미널", "홈에서 새 터미널", "폴더를 골라 새 터미널"]),
  );
  fireEvent.keyDown(window, { code: "KeyT", ctrlKey: true, shiftKey: true });
  await sent(wire, "terminal.create");
  await reply(wire, "terminal.create", session("n"));
  await waitFor(() => expect(useNewTerminal.getState().busy).toBe(false));
  useCurrentProject.getState().set("a");
  act(() =>
    commands()
      .find((command) => command.label === "홈에서 새 터미널")!
      .run(),
  );
  await sent(wire, "terminal.create", 2);
  expect(created(wire, 1)).toMatchObject({ projectId: null, cwd: null });
});

test("a popout takes the shell of the active pane, and says so when that pane has none", async () => {
  openShell("s1");
  openShell("s2", "right", "s1");
  await connected();
  const popout = () =>
    act(() =>
      useCommands
        .getState()
        .list()
        .find((command) => command.id === "term.popout")!
        .run(),
    );
  popout();
  expect(openPopout).toHaveBeenCalledWith("terminal", "s2");
  act(() => void openTarget({ kind: "run", id: "r" }));
  popout();
  expect(said.map((item) => item.title)).toEqual(["먼저 터미널을 여세요"]);
  expect(openPopout).toHaveBeenCalledTimes(1);
});

test("a complete list removes the panes of ended shells from every tab, but not of launched ones", async () => {
  openShell("s1");
  openShell("ended", "right", "s1");
  openShell("ended2");
  openShell("s9");
  act(() => openLaunched(["launched"], "5", "behind"));
  const { wire } = mount({ page: true });
  await listed(wire, [session("s1", { projectId: "a" }), session("s9")], "2");
  await waitFor(() => expect(shells()).toEqual([["s1"], ["s9"], ["launched"]]));
});

test("a popout's request opens in the main window, in that shell's folder", async () => {
  const { wire } = await connected();
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  act(() => {
    window.dispatchEvent(
      new CustomEvent("devbox://open-main", {
        detail: { newTerminal: { kind: "terminal", id: "popped" } },
        cancelable: true,
      }),
    );
  });
  await sent(wire, "terminal.current_directory");
  expect(wire.request("terminal.current_directory").params).toEqual({ id: "popped" });
  await reply(wire, "terminal.current_directory", { path: "/popped/folder" });
  await sent(wire, "terminal.create");
  expect(wire.request("terminal.create").params).toMatchObject({ projectId: null, cwd: "/popped/folder" });
  stop();
});
