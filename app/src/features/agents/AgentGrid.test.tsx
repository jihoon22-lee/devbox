import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { messageFor } from "../../rpc/messages";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { AgentDataProvider } from "./AgentData";
import { AgentGrid, GridPane } from "./AgentGrid";
import { AgentList } from "./AgentList";
import { AgentRow } from "./AgentRow";
import { AgentHeader } from "./detail/AgentHeader";
import { useAgentsData } from "./hooks";
import { chatTask, profiles, task } from "./test-fixtures";
import { useAgentsUi } from "./ui";

const terminal = vi.fn();
vi.mock("../terminal/TerminalView", () => ({
  TerminalView: (props: unknown) => {
    terminal(props);
    return <div />;
  },
}));
beforeEach(() => {
  useAgentsUi.getState().resetFilter();
  useCurrentProject.setState({ id: undefined, unlinked: false });
  terminal.mockClear();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
test.each([
  [4, 2],
  [5, 3],
  [9, 3],
  [10, 4],
])("%i tasks use %i columns with read-only previews", async (count, columns) => {
  const open = vi.fn();
  render(<AgentGrid tasks={Array.from({ length: count }, (_, i) => task(String(i)))} onOpen={open} />);
  expect(screen.getByRole("region", { name: "에이전트 터미널 격자" })).toHaveStyle({
    gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
  });
  // Tile layout and navigation are ready before the shared terminal renderer loads.
  fireEvent.click(screen.getByRole("button", { name: "작업 0 터미널 미리보기" }));
  expect(open).toHaveBeenCalledWith("0");
  await waitFor(() =>
    expect(terminal).toHaveBeenCalledWith(expect.objectContaining({ readOnly: true, scale: expect.any(Number) })),
  );
});
test("tiles retain title and state without a session and observe cell width", async () => {
  const observers: ResizeObserverCallback[] = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: ResizeObserverCallback) {
        observers.push(callback);
      }
      observe() {}
      disconnect() {}
    },
  );
  render(
    <AgentGrid tasks={[{ ...task("a", "preparing"), terminalId: null }, task("b", "waiting")]} onOpen={() => {}} />,
  );
  expect(screen.getByRole("button", { name: "작업 a 터미널 미리보기" })).toHaveTextContent("준비 중");
  act(() => observers[1]!([{ contentRect: { width: 350 } } as ResizeObserverEntry], {} as ResizeObserver));
  await waitFor(() =>
    expect(terminal).toHaveBeenLastCalledWith(expect.objectContaining({ id: "t", readOnly: true, scale: 0.75 })),
  );
  vi.unstubAllGlobals();
});

test("a focused grid tile remains live while closed tiles disappear and arrivals wait for resume", async () => {
  const open = vi.fn();
  const a = chatTask("a");
  const b = chatTask("b");
  const c = chatTask("c");
  const view = render(<AgentGrid tasks={[a, b, c]} onOpen={open} />);
  const grid = within(screen.getByRole("region", { name: "에이전트 터미널 격자" }));
  const focused = grid.getByRole("button", { name: "작업 a 대화 열기" });
  act(() => focused.focus());
  view.rerender(
    <AgentGrid tasks={[c, chatTask("new"), chatTask("a", "waiting"), chatTask("b", "closed")]} onOpen={open} />,
  );
  expect(grid.getAllByRole("button")[0]).toBe(focused);
  expect(focused).toHaveFocus();
  expect(focused).toHaveTextContent("입력 대기");
  expect(grid.queryByText("작업 b")).toBeNull();
  expect(grid.queryByText("작업 new")).toBeNull();
  expect(screen.getByText("새 항목 1개")).toBeVisible();
  await userEvent.keyboard("{Enter}");
  expect(open).toHaveBeenCalledWith("a");
  await userEvent.click(screen.getByRole("button", { name: "정렬 재개" }));
  expect(grid.getAllByRole("button")[0]).toHaveTextContent("작업 c");
  expect(grid.getByText("작업 new")).toBeVisible();
});

test("closed work never appears in grid previews or column counts", () => {
  const tasks = [task("a"), task("b"), task("c"), task("d"), task("closed", "closed")];
  render(<AgentGrid tasks={tasks} onOpen={() => {}} />);
  expect(screen.queryByRole("button", { name: "작업 closed 터미널 미리보기" })).toBeNull();
  expect(screen.getByRole("region", { name: "에이전트 터미널 격자" })).toHaveStyle({
    gridTemplateColumns: "repeat(2, minmax(0, 1fr))",
  });
});

test("agent_state_mark_matches_across_list_header_and_grid", async () => {
  const wire = new ProjectWire();
  const items = [
    { ...task("w", "waiting"), attention: { kind: "input", message: "Bash: pnpm test", atMs: 1 } },
    { ...task("i", "idle"), attention: { kind: "idle", message: "다음 지시를 기다립니다", atMs: 1 } },
    task("r", "running"),
  ];
  render(
    <RpcProvider client={wire.client}>
      {items.map((item) => (
        <div key={item.id}>
          <AgentRow task={item} selected={false} place="devbox" toolName="Claude Code" now={1000} />
          <AgentHeader task={item} place="devbox" toolName="Claude Code" />
        </div>
      ))}
      <AgentGrid tasks={items} onOpen={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const expected = {
    w: { state: "waiting", name: "입력 대기", tone: "var(--warn)" },
    i: { state: "idle", name: "다음 지시 대기", tone: "var(--fg-muted)" },
    r: { state: "running", name: "실행 중", tone: "var(--progress)" },
  } as const;
  for (const [id, want] of Object.entries(expected)) {
    const surfaces = {
      row: screen.getByRole("button", { name: new RegExp(`작업 ${id}(?! 터미널 미리보기| 메뉴)`) }),
      header: screen.getByRole("heading", { name: `작업 ${id}` }).closest("header")!,
      grid: screen.getByRole("button", { name: `작업 ${id} 터미널 미리보기` }),
    };
    const seen = Object.entries(surfaces).map(([surface, element]) => {
      // Each surface shows the state name once, as text.
      const name = within(element).getByText(want.name, { exact: true });
      const mark = name.closest<HTMLElement>("[data-state]");
      const icon = mark?.querySelector("svg");
      return {
        surface,
        state: mark?.dataset.state,
        name: name.textContent,
        icon: icon?.getAttribute("class"),
        hidden: icon?.getAttribute("aria-hidden"),
        tone: icon?.style.color,
      };
    });
    const icon = seen[0]?.icon;
    expect(icon).toBeTruthy();
    expect(seen).toEqual(
      ["row", "header", "grid"].map((surface) => ({
        surface,
        state: want.state,
        name: want.name,
        icon,
        hidden: "true",
        tone: want.tone,
      })),
    );
  }
  // The detail header no longer draws a second state picture next to the name.
  expect(screen.queryAllByRole("img")).toHaveLength(0);
});

function ListAndGrid() {
  const data = useAgentsData();
  return (
    <>
      <div data-testid="list">
        <AgentList data={data} header={null} />
      </div>
      <div data-testid="grid">
        <AgentGrid tasks={data.tasks} onOpen={() => {}} />
      </div>
    </>
  );
}
test.each([
  ["the profile list names the tool", { items: profiles }, "Codex"],
  ["the profile list has not arrived", undefined, "codex"],
  ["the profile list has no such tool", { items: profiles.filter((p) => p.id !== "codex") }, "codex"],
])("row_and_grid_show_project_and_tool: %s", async (_, profileList, tool) => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <AgentDataProvider>
          <ListAndGrid />
        </AgentDataProvider>
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items: [{ ...projects[0]!, name: "app" }] });
    wire.reply("agents.list", { rev: "1", items: [{ ...task("c"), profile: "codex" }] });
    if (profileList) wire.reply("agents.profiles", profileList);
  });
  const row = within(await screen.findByRole("region", { name: "실행 중" })).getByRole("button", {
    name: /^작업 c(?! 메뉴)/,
  });
  // The second line of the row: project · tool, and that it runs in a terminal.
  expect(row.children[1]).toHaveTextContent(new RegExp(`^app · ${tool} 터미널$`));
  const tile = screen.getByRole("button", { name: "작업 c 터미널 미리보기" });
  expect(within(tile).getByText(`app · ${tool}`, { exact: true })).toBeInTheDocument();
  // The tile keeps its name; a screen reader gets the state, project and tool as its description.
  expect(tile).toHaveAccessibleDescription(`실행 중 app · ${tool}`);
});

test("grid displays compact git stats and filters open tasks", async () => {
  const stats = new Map([["a", { id: "a", changedFiles: 1, added: 12, removed: 3, ahead: 2, behind: 0 }]]);
  render(
    <AgentGrid
      tasks={[
        { ...task("a", "waiting"), profile: "claude" },
        { ...task("b", "running"), profile: "codex" },
      ]}
      stats={stats}
      onOpen={() => {}}
    />,
  );
  const tileA = screen.getByRole("button", { name: "작업 a 터미널 미리보기" });
  expect(within(tileA).getByText(/커밋 2 · \+12 −3/)).toBeInTheDocument();
  await userEvent.selectOptions(screen.getByLabelText("도구 필터"), "codex");
  expect(screen.queryByRole("button", { name: "작업 a 터미널 미리보기" })).toBeNull();
  expect(screen.getByRole("button", { name: "작업 b 터미널 미리보기" })).toBeInTheDocument();
  await userEvent.selectOptions(screen.getByLabelText("상태 필터"), "failed");
  expect(screen.getByText("조건에 맞는 에이전트 작업이 없습니다")).toBeInTheDocument();
  await userEvent.click(screen.getAllByRole("button", { name: "필터 초기화" })[0]!);
  expect(screen.getByRole("button", { name: "작업 a 터미널 미리보기" })).toBeInTheDocument();
});

const scoped = [
  { ...task("in-a"), projectId: "a" },
  { ...task("linked"), projectId: "a", location: "managed" as const, baseBranch: null, worktreePath: null },
  { ...task("in-b"), projectId: "b" },
  { ...task("free"), projectId: null, location: "directory" as const, baseBranch: null, worktreePath: null },
];
async function showListAndGrid() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <AgentDataProvider>
          <ListAndGrid />
        </AgentDataProvider>
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items: projects });
    wire.reply("agents.list", { rev: "1", items: scoped });
    wire.reply("agents.profiles", { items: profiles });
  });
  await within(screen.getByTestId("list")).findByText("작업 in-a");
}
const shown = (view: "list" | "grid") =>
  scoped.filter((item) => within(screen.getByTestId(view)).queryByText(item.title) !== null).map((item) => item.id);

test.each([
  ["project", { id: "a", unlinked: false }, ["in-a", "linked"]],
  ["unlinked", { id: undefined, unlinked: true }, ["free"]],
])("[지금 범위] keeps the same tasks in the list and the grid: %s", async (_, scope, expected) => {
  useCurrentProject.setState(scope);
  await showListAndGrid();
  const [place] = screen.getAllByRole("combobox", { name: "위치 필터" });
  await userEvent.selectOptions(place!, "지금 범위");
  expect(shown("list")).toEqual(expected);
  expect(shown("grid")).toEqual(expected);
});

test("the scope of everything has no [지금 범위], and a kept choice hides nothing", async () => {
  useAgentsUi.getState().setFilter({ place: "current" });
  await showListAndGrid();
  expect(screen.queryByRole("option", { name: "지금 범위" })).toBeNull();
  for (const place of screen.getAllByRole("combobox", { name: "위치 필터" }))
    expect(place).toHaveDisplayValue("모든 위치");
  expect(screen.queryByRole("button", { name: "필터 초기화" })).toBeNull();
  const every = scoped.map((item) => item.id);
  expect(shown("list")).toEqual(every);
  expect(shown("grid")).toEqual(every);
});

/** The grid's pane with both lists requested and unanswered. */
async function mountPane() {
  const wire = new ProjectWire();
  useAgentsUi.getState().setCreating(false);
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <AgentDataProvider>
          <GridPane />
        </AgentDataProvider>
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  return wire;
}
const offered = () => screen.queryByRole("button", { name: "새 에이전트 작업" });

test.each([
  ["no task", []],
  ["closed work only", [task("c", "closed", Date.now())]],
])("the empty grid offers a new task, also before the project list arrives: %s", async (_, items) => {
  const wire = await mountPane();
  // Nothing is decided before the list arrives.
  expect(offered()).toBeNull();
  await act(async () => wire.reply("agents.list", { rev: "1", items }));
  expect(await screen.findByText("열린 에이전트 작업이 없습니다")).toBeInTheDocument();
  await userEvent.click(offered()!);
  expect(useAgentsUi.getState().creating).toBe(true);
  useAgentsUi.getState().setCreating(false);
});

test("the empty grid shows a failed project list beside its action", async () => {
  const wire = await mountPane();
  await act(async () => {
    wire.fail("projects.list");
    wire.reply("agents.list", { rev: "1", items: [] });
  });
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(messageFor("internal").title);
  expect(offered()).toBeInTheDocument();
  await userEvent.click(within(alert).getByRole("button", { name: "다시 확인" }));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(2));
  await act(async () => wire.reply("projects.list", { rev: "1", items: [] }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

test("the grid's pane shows a failed task list and reads it again", async () => {
  const wire = await mountPane();
  await act(async () => wire.fail("agents.list"));
  const alert = await screen.findByRole("alert");
  expect(offered()).toBeNull();
  await userEvent.click(within(alert).getByRole("button", { name: "다시 확인" }));
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(2));
});

test("the tile of a conversation shows no terminal", () => {
  const open = vi.fn();
  render(<AgentGrid tasks={[chatTask("c")]} onOpen={open} />);
  expect(screen.getByText("대화로 실행하는 작업입니다")).toBeInTheDocument();
  expect(terminal).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "작업 c 대화 열기" }));
  expect(open).toHaveBeenCalledWith("c");
});
