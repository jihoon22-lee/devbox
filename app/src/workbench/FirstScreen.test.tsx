import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import { AgentDataProvider } from "../features/agents/AgentData";
import type { AgentTask } from "../features/agents/model";
import { useAgentsUi } from "../features/agents/ui";
import { NotesWire } from "../features/notes/test-wire";
import { useCurrentProject } from "../features/projects/store";
import { TerminalCommands } from "../features/terminal/TerminalCommands";
import type { Session } from "../features/terminal/useSessions";
import { RpcError } from "../rpc/client";
import { RpcProvider } from "../rpc/RpcProvider";
import { activeSource, useStartSource } from "../shell/startSource";
import { TooltipProvider, useToasts } from "../ui";
import { Area } from "./Area";
import { FirstScreen } from "./FirstScreen";
import { goSection } from "./history";
import { watchInput } from "./input";
import { KINDS, type PaneKinds } from "./kinds";
import { type Layout, prune, targetsIn } from "./layout";
import { splitPane } from "./menus";
import { newTab, openTarget, requestFocus } from "./open";
import { changeLayout, resetWorkbench, useWorkbench } from "./store";
import { targetKey } from "./target";
import { fakeKinds, mounts, section } from "./test-kinds";

vi.mock("./history", async (original) => ({
  ...(await original<typeof import("./history")>()),
  goSection: vi.fn(),
}));

/** A task pane that offers the folder of its task, as the real one does. */
function Task({ id }: { id: string }) {
  useStartSource("page", { kind: "folder", path: "/work/task" });
  useEffect(() => {
    mounts.set(id, (mounts.get(id) ?? 0) + 1);
  }, [id]);
  return <input aria-label={`${id} 입력`} />;
}
const kinds: PaneKinds = {
  ...fakeKinds,
  agent: { icon: <i />, render: (target) => <Task id={target.id} /> },
  empty: KINDS.empty!,
  document: { icon: <i />, render: () => <i /> },
};

const task = (id: string, over: Partial<AgentTask> = {}) =>
  ({
    id,
    title: id,
    projectId: "a",
    profile: "claude",
    state: "running",
    prompt: "",
    sessionId: "s",
    createdMs: 1,
    updatedMs: 1,
    closedMs: null,
    startingSinceMs: null,
    attention: null,
    followUps: [],
    firstInstruction: null,
    ...over,
  }) as AgentTask;
const shell = (id: string, over: Partial<Session> = {}): Session => ({
  id,
  title: id,
  projectId: "a",
  cwd: "/fixture",
  command: "bash",
  kind: "shell",
  alive: true,
  createdMs: 1,
  ...over,
});

let wire: NotesWire;
let tasks: AgentTask[];
let sessions: Session[];
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  mounts.clear();
  useToasts.setState({ items: [] });
  useAgentsUi.getState().setCreating(false);
  useCurrentProject.getState().set(undefined);
  vi.mocked(goSection).mockClear();
  tasks = [];
  sessions = [];
  wire = new NotesWire();
  wire.handlers["agents.list"] = () => ({ rev: "1", items: tasks });
  wire.handlers["agents.profiles"] = () => ({ items: [] });
  wire.handlers["terminal.list"] = () => ({ rev: "1", items: sessions });
  wire.handlers["projects.list"] = () => ({
    rev: "1",
    items: [{ id: "a", name: "alpha", path: "/fixture/alpha", favorite: false, addedMs: 1 }],
  });
});

/** As `Shell` does it: the new note asks where the user went while it was made. */
function Watch() {
  useEffect(() => watchInput(window), []);
  return null;
}
const show = () =>
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <TooltipProvider>
          <Watch />
          <TerminalCommands />
          <Area kinds={kinds} />
        </TooltipProvider>
      </AgentDataProvider>
    </RpcProvider>,
  );
const layout = () => useWorkbench.getState().layout;
const open = (...args: Parameters<typeof openTarget>) => act(() => void openTarget(...args));
const tabKeys = (index = 0) => targetsIn((layout() as Layout).tabs[index]!.root).map(targetKey);
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const starts = ["새 에이전트 작업 Ctrl+Shift+N", "새 터미널 Ctrl+Shift+T", "새 노트"];

test("the first screen names recent shells from one list and follows later changes", async () => {
  sessions = [shell("s1", { title: "build" })];
  const watch = vi.spyOn(wire.client, "subscribe");
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <TooltipProvider>
          <FirstScreen />
        </TooltipProvider>
      </AgentDataProvider>
    </RpcProvider>,
  );
  expect(await screen.findByRole("button", { name: /build.*alpha/ })).toBeVisible();
  expect(wire.requests("terminal.list")).toEqual([{ projectId: null }]);
  expect(watch.mock.calls.filter(([topic]) => topic === "terminal.changed")).toHaveLength(1);

  wire.handlers["terminal.list"] = () => ({ rev: "2", items: [shell("s1", { title: "lint", projectId: null })] });
  await act(async () => wire.emit("terminal.changed", { rev: "2" }));
  expect(await screen.findByRole("button", { name: /lint/ })).toBeVisible();
  expect(screen.queryByText("build")).toBeNull();
  expect(screen.queryByText("alpha")).toBeNull();
  expect(wire.requests("terminal.list")).toHaveLength(2);

  wire.handlers["terminal.list"] = () => ({ rev: "3", items: [shell("s1", { title: "lint" })] });
  await act(async () => wire.emit("terminal.changed", { rev: "3" }, "3"));
  expect(await screen.findByRole("button", { name: /lint.*alpha/ })).toBeVisible();
  expect(wire.requests("terminal.list")).toHaveLength(3);
});

test("the workbench names recent shells from one list with the command provider mounted", async () => {
  sessions = [shell("s1", { title: "build" })];
  show();
  expect(await screen.findByRole("button", { name: /build.*alpha/ })).toBeVisible();
  expect(wire.requests("terminal.list")).toEqual([{ projectId: null }]);
});

test("a shell picked with no tab open becomes the one tab and takes the focus", async () => {
  sessions = [shell("s1", { title: "build" })];
  show();
  await userEvent.click(await screen.findByRole("button", { name: /build/ }));
  expect(layout().tabs).toHaveLength(1);
  expect(tabKeys()).toEqual(["terminal:s1"]);
  expect(section("terminal:s1")).toHaveFocus();
});

test("an empty pane beside a task is filled in place and the task stays mounted", async () => {
  sessions = [shell("s1", { title: "build" })];
  show();
  open({ kind: "agent", id: "T" });
  open({ kind: "empty", id: "e" }, { place: "right" });
  await userEvent.click(await screen.findByRole("button", { name: /build/ }));
  expect(layout().tabs).toHaveLength(1);
  expect(tabKeys()).toEqual(["agent:T", "terminal:s1"]);
  expect(mounts.get("T")).toBe(1);
});

test("an empty pane split off a task starts a shell, and offers the next task, in that folder", async () => {
  wire.handlers["terminal.create"] = () => shell("made");
  show();
  open({ kind: "agent", id: "T" });
  act(() => splitPane("agent:T", "right", kinds));
  expect(activeSource()).toEqual({ kind: "folder", path: "/work/task" });
  await userEvent.click(button(starts[1]!));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  expect(wire.requests("terminal.create")[0]).toMatchObject({ cwd: "/work/task" });
  await waitFor(() => expect(tabKeys()).toEqual(["agent:T", "terminal:made"]));
});

test("a pane filled while its shell is made keeps the choice, and the shell goes to a tab behind", async () => {
  tasks = [task("W", { state: "waiting" })];
  let answer!: (session: Session) => void;
  wire.handlers["terminal.create"] = () => new Promise<Session>((resolve) => (answer = resolve));
  show();
  act(() => newTab());
  const waiting = await screen.findByRole("region", { name: "입력 대기" });
  await userEvent.click(button(starts[1]!));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  await userEvent.click(within(waiting).getByRole("button"));
  await act(async () => answer(shell("made")));
  await waitFor(() => expect(layout().tabs).toHaveLength(2));
  expect(tabKeys(0)).toEqual(["agent:W"]);
  expect(tabKeys(1)).toEqual(["terminal:made"]);
  expect(layout().active).toBe(layout().tabs[0]!.id);
  expect(section("agent:W")).toHaveFocus();
});

test("with both lists failed the three buttons stay and a new shell is still asked for", async () => {
  wire.handlers["agents.list"] = () => {
    throw new RpcError("internal");
  };
  wire.handlers["terminal.list"] = wire.handlers["agents.list"];
  wire.handlers["terminal.create"] = () => shell("made");
  show();
  await waitFor(() => expect(screen.getAllByRole("button", { name: "다시 확인" })).toHaveLength(2));
  for (const name of starts) expect(button(name)).toBeEnabled();
  expect(screen.queryByRole("region", { name: "최근 작업" })).toBeNull();
  await userEvent.click(button(starts[1]!));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
});

test("the new task button opens the start window", async () => {
  show();
  await userEvent.click(button(starts[0]!));
  expect(useAgentsUi.getState().creating).toBe(true);
});

const made = { path: "새 노트.md", rev: { hash: "h", size: 1, mtimeNs: "1", ino: "1" } };
const note = targetKey({ kind: "document", root: "vault", path: "새 노트.md" });

test("a new note fills the pane it was asked from", async () => {
  wire.handlers["notes.create"] = () => made;
  show();
  act(() => newTab());
  await userEvent.click(button(starts[2]!));
  await waitFor(() => expect(layout().tabs.flatMap((tab) => targetsIn(tab.root))).toHaveLength(1));
  await waitFor(() => expect(tabKeys()).toEqual([note]));
  // The key has quotes, which a selector cannot hold.
  expect(document.activeElement?.getAttribute("data-pane-target")).toBe(note);
});

test("a note made after its pane was filled opens behind and leaves the focus", async () => {
  tasks = [task("W", { state: "waiting" })];
  let answer!: (result: typeof made) => void;
  wire.handlers["notes.create"] = () => new Promise<typeof made>((resolve) => (answer = resolve));
  show();
  act(() => newTab());
  const waiting = await screen.findByRole("region", { name: "입력 대기" });
  await userEvent.click(button(starts[2]!));
  await waitFor(() => expect(wire.requests("notes.create")).toHaveLength(1));
  await userEvent.click(within(waiting).getByRole("button"));
  await act(async () => answer(made));
  await waitFor(() => expect(layout().tabs).toHaveLength(2));
  expect(tabKeys(0)).toEqual(["agent:W"]);
  expect(tabKeys(1)).toEqual([note]);
  expect(layout().active).toBe(layout().tabs[0]!.id);
  expect(section("agent:W")).toHaveFocus();
});

test("a last shell that ends by itself puts the focus on no button, so a typed Enter starts nothing", async () => {
  show();
  open({ kind: "terminal", id: "s1" });
  act(() => screen.getByRole("textbox", { name: "s1 입력" }).focus());
  act(() => void changeLayout((layout) => prune(layout, (target) => target.kind !== "terminal")));
  expect(layout().tabs).toHaveLength(0);
  expect(document.body).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(useAgentsUi.getState().creating).toBe(false);
});

test("five waiting tasks at most, and the rest are left to the agent list", async () => {
  tasks = Array.from({ length: 6 }, (_, index) => task(`w${index}`, { state: "waiting", updatedMs: index }));
  show();
  const waiting = await screen.findByRole("region", { name: "입력 대기" });
  expect(within(waiting).getAllByRole("listitem")).toHaveLength(5);
  expect(screen.queryByRole("region", { name: "최근 작업" })).toBeNull();
  await userEvent.click(within(waiting).getByRole("button", { name: "에이전트 목록 보기" }));
  expect(goSection).toHaveBeenCalledWith("/agents");
});

test("recent work holds every project and names it, whatever the scope", async () => {
  useCurrentProject.getState().set("b");
  sessions = [shell("s1", { title: "build", createdMs: Date.now() - 180_000 })];
  tasks = [task("I", { state: "idle" })];
  show();
  const recent = await screen.findByRole("region", { name: "최근 작업" });
  await waitFor(() => expect(within(recent).getByRole("button", { name: /build.*alpha.*3분 전/ })).toBeVisible());
  expect(within(recent).getByRole("button", { name: /다음 지시 대기/ })).toBeVisible();
  expect(screen.queryByRole("region", { name: "입력 대기" })).toBeNull();
});

test("closing the last tab leaves the focus on the first button, and a second new tab adds none", async () => {
  show();
  act(() => newTab());
  act(() => newTab());
  expect(layout().tabs).toHaveLength(1);
  expect(button(starts[0]!)).toHaveFocus();
  fireEvent.keyDown(document.activeElement!, { key: "W", code: "KeyW", ctrlKey: true, shiftKey: true });
  expect(layout().tabs).toHaveLength(0);
  expect(button(starts[0]!)).toHaveFocus();
});

test("an empty pane asked for the focus again hands it to the first button", () => {
  show();
  act(() => newTab());
  act(() => screen.getByRole("button", { name: "새 탭" }).focus());
  act(() => requestFocus(layout().tabs[0]!.focused));
  expect(button(starts[0]!)).toHaveFocus();
});
