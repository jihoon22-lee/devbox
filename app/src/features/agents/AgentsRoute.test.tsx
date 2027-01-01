import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLayout } from "../../shell/layout";
import { activePane, targetsIn } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { task } from "./test-fixtures";
import { renderAgents } from "./test-panes";
import { useAgentsUi } from "./ui";

vi.mock("../terminal/TerminalView", () => ({
  TerminalView: ({ id }: { id: string }) => <div data-testid={`view-${id}`} />,
}));

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useAgentsUi.getState().resetFilter();
  useCurrentProject.setState({ id: undefined, unlinked: false });
  useLayout.setState({ listCollapsed: false, listAutoCollapsed: false, bottomOpen: false });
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
  vi.unstubAllGlobals();
});

const tabs = () => useWorkbench.getState().layout.tabs;
const shown = () => activePane(useWorkbench.getState().layout);
const panes = () =>
  tabs().map((tab) => targetsIn(tab.root).map((target) => ("id" in target ? target.id : target.kind)));
const list = () => screen.getByRole("complementary", { name: "목록" });
const row = (id: string) => within(list()).findByRole("button", { name: new RegExp(`^작업 ${id}(?! 메뉴)`) });
async function menu(id: string, item: string) {
  await userEvent.click(within(list()).getByRole("button", { name: `작업 ${id} 메뉴` }));
  await userEvent.click(await screen.findByRole("menuitem", { name: item }));
}

test("a row previews its task, and two tasks can stand side by side from the row menu", async () => {
  const { view } = await renderAgents([task("a1"), task("b2")]);
  await userEvent.click(await row("a1"));
  expect(panes()).toEqual([["a1"]]);
  expect(tabs()[0]!.preview).toBe(true);
  expect(await row("a1")).toHaveAttribute("aria-current", "true");
  await userEvent.click(await row("b2"));
  expect(panes()).toEqual([["b2"]]);
  await userEvent.click(await row("a1"));
  await menu("b2", "현재 칸 오른쪽으로");
  await waitFor(() => expect(panes()).toEqual([["a1", "b2"]]));
  await waitFor(() => expect(screen.getAllByRole("article", { name: "에이전트 작업 상세" })).toHaveLength(2));
  expect(await row("b2")).toHaveAttribute("aria-current", "true");
  expect(await row("a1")).not.toHaveAttribute("aria-current");
  // The address only chooses the list.
  expect(view.router.state.location.pathname).toBe("/agents");
  expect(view.router.state.location.search).not.toHaveProperty("id", "b2");
});

test("the row menu opens the folder of an open task only", async () => {
  await renderAgents([task("a1"), task("c3", "closed", Date.now())]);
  await row("a1");
  await userEvent.click(within(list()).getByRole("button", { name: "작업 c3 메뉴" }));
  const items = (await screen.findAllByRole("menuitem")).map((item) => item.textContent);
  expect(items).toEqual(["새 탭에서 열기", "현재 칸 오른쪽으로", "현재 칸 아래로", "새 창으로"]);
  await userEvent.keyboard("{Escape}");
  await menu("a1", "이 폴더 보기");
  await waitFor(() => expect(shown()).toEqual({ kind: "folder", task: "a1" }));
});

test("the grid opens as an ordinary tab, is pressed while active, and a tile previews beside it", async () => {
  await renderAgents([task("a1")]);
  await row("a1");
  const grid = () => within(list()).getByRole("button", { name: "격자" });
  expect(within(list()).queryByRole("button", { name: "목록" })).toBeNull();
  expect(grid()).toHaveAttribute("aria-pressed", "false");
  await userEvent.click(grid());
  expect(grid()).toHaveAttribute("aria-pressed", "true");
  expect(shown()).toEqual({ kind: "page", name: "agents-grid" });
  expect(tabs()[0]!.preview).toBeFalsy();
  await userEvent.click(await screen.findByRole("button", { name: "작업 a1 터미널 미리보기" }));
  expect(shown()).toEqual({ kind: "agent", id: "a1" });
  expect(tabs()).toHaveLength(2);
  expect(tabs()[1]!.preview).toBe(true);
  expect(grid()).toHaveAttribute("aria-pressed", "false");
});

test("the past conversations open as an ordinary tab from the head of the list", async () => {
  await renderAgents([task("a1")]);
  await row("a1");
  const past = () => within(list()).getByRole("button", { name: "지난 대화" });
  expect(past()).toHaveAttribute("aria-pressed", "false");
  await userEvent.click(past());
  expect(past()).toHaveAttribute("aria-pressed", "true");
  expect(shown()).toEqual({ kind: "page", name: "agents-history" });
  expect(tabs()[0]!.preview).toBeFalsy();
  expect(await screen.findByRole("tab", { name: /^지난 대화/ })).toBeInTheDocument();
});

test("the last of 300 tasks opens", async () => {
  await renderAgents(Array.from({ length: 300 }, (_, index) => task(`n${index}`, "running", 300 - index)));
  await userEvent.click(await row("n299"));
  expect(shown()).toEqual({ kind: "agent", id: "n299" });
  expect(await screen.findByRole("article", { name: "에이전트 작업 상세" })).toHaveTextContent("작업 n299");
}, 60_000);

test("a task the list no longer has opens through agents.get, and a missing one offers [닫기]", async () => {
  const { wire } = await renderAgents([], { gets: [task("old", "closed")] });
  act(() => void openTarget({ kind: "agent", id: "old" }));
  expect(await screen.findByRole("article", { name: "에이전트 작업 상세" })).toHaveTextContent("작업 old");
  await act(async () => void (await closeTargets(["agent:old"])));
  delete wire.handlers["agents.get"];
  act(() => void openTarget({ kind: "agent", id: "gone" }));
  await waitFor(() => expect(wire.requests("agents.get").at(-1)).toMatchObject({ params: { id: "gone" } }));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.get", -1).id,
      error: { code: "agents.not_found", detail: { id: "gone" } },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("에이전트 작업을 찾을 수 없습니다");
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(tabs()).toHaveLength(0);
});

test("three presses of Ctrl+Shift+J show three waiting tasks in one tab", async () => {
  await renderAgents([task("w1", "waiting", 1), task("w2", "waiting", 2), task("w3", "waiting", 3)]);
  await row("w1");
  const seen: unknown[] = [];
  for (let press = 0; press < 3; press++) {
    await userEvent.keyboard("{Control>}{Shift>}J{/Shift}{/Control}");
    seen.push(shown());
    expect(tabs()).toHaveLength(1);
  }
  expect(new Set(seen.map((target) => JSON.stringify(target))).size).toBe(3);
});

/** Two that look alike, told apart by their tool. */
const twins = () => [
  { ...task("one", "running", 1), title: "같은 제목", profile: "claude" },
  { ...task("two", "running", 2), title: "같은 제목", profile: "codex" },
];
/** The tool of each row, in their order, with a mark at the chosen one. */
const rowTools = () =>
  within(list())
    .getAllByRole("button", { name: /^(같은 제목|바꾼 제목)(?! 메뉴)/ })
    .map((one) => {
      const tool = one.textContent!.includes("Codex") ? "Codex" : "Claude Code";
      return one.getAttribute("aria-current") === "true" ? `[${tool}]` : tool;
    });

test("the_chosen_task_stays_chosen", async () => {
  const { wire } = await renderAgents(twins());
  const [codex] = await within(list()).findAllByRole("button", { name: /^같은 제목(?! 메뉴)/ });
  await userEvent.click(codex!);
  expect(shown()).toEqual({ kind: "agent", id: "two" });
  expect(rowTools()).toEqual(["[Codex]", "Claude Code"]);
  const tool = within(list()).getByLabelText("도구 필터");
  await userEvent.selectOptions(tool, "claude");
  expect(rowTools()).toEqual(["Claude Code"]);
  await userEvent.selectOptions(tool, "");
  expect(rowTools()).toEqual(["[Codex]", "Claude Code"]);

  // The other one comes first, in another group, and both get another title.
  let rev = 1;
  const change = async (items: ReturnType<typeof task>[]) => {
    const now = String(++rev);
    wire.handlers["agents.list"] = () => ({ rev: now, items });
    wire.handlers["agents.get"] = (({ id }: { id: string }) => items.find((item) => item.id === id)) as never;
    const { id: subId } = wire.sent.findLast((message) => message.topic === "agents.changed")!;
    await act(async () => wire.deliver({ type: "event", subId, rev: now, payload: {} }));
  };
  const [one, two] = twins();
  act(() =>
    within(list())
      .getAllByRole("button", { name: /^같은 제목(?! 메뉴)/ })[0]!
      .focus(),
  );
  await change([
    { ...one!, state: "waiting", updatedMs: 3 },
    { ...two!, title: "바꾼 제목" },
  ]);
  await waitFor(() => expect(document.activeElement).toHaveTextContent("바꾼 제목"));
  expect(rowTools()).toEqual(["[Codex]", "Claude Code"]);
  expect(within(list()).getByRole("region", { name: "고정 당시 실행 중" })).toHaveTextContent("입력 대기");
  await userEvent.click(within(list()).getByRole("button", { name: "정렬 재개" }));
  expect(rowTools()).toEqual(["Claude Code", "[Codex]"]);
  expect(document.activeElement).toHaveTextContent("바꾼 제목");
  // Its own state changes: the row moves to another group, and the focus goes along.
  await change([
    { ...one!, title: "바꾼 제목" },
    { ...two!, title: "바꾼 제목", state: "review", updatedMs: 4 },
  ]);
  await waitFor(() => expect(rowTools()).toEqual(["[Codex]", "Claude Code"]));
  expect(document.activeElement).toHaveAttribute("aria-current", "true");
  expect(shown()).toEqual({ kind: "agent", id: "two" });
  expect(tabs()).toHaveLength(1);
});

test("the focus of a row that a filter hides is not given to it again later", async () => {
  await renderAgents(twins());
  const [codex] = await within(list()).findAllByRole("button", { name: /^같은 제목(?! 메뉴)/ });
  codex!.focus();
  act(() => useAgentsUi.getState().setFilter({ profile: "claude" }));
  expect(document.activeElement).toBe(document.body);
  act(() => useAgentsUi.getState().resetFilter());
  expect(rowTools()).toHaveLength(2);
  expect(document.activeElement).toBe(document.body);
});

test("a new task selection and Ctrl+Shift+J reveal only the chosen arrivals in a held list", async () => {
  const old = task("old");
  const items = [old, task("new", "running", 3), task("ask", "waiting"), task("later", "review")];
  const { wire } = await renderAgents([old], { gets: items });
  await userEvent.click(await row("old"));
  // Creating a task can open its detail before the new list arrives.
  act(() => void openTarget({ kind: "agent", id: "new" }));
  wire.handlers["agents.list"] = () => ({ rev: "2", items });
  const { id: subId } = wire.sent.findLast((message) => message.topic === "agents.changed")!;
  await act(async () => wire.deliver({ type: "event", subId, rev: "2", payload: {} }));
  expect(await row("new")).toHaveAttribute("aria-current", "true");
  expect(within(list()).getByText("새 항목 2개")).toBeVisible();
  expect(within(list()).queryByText("작업 ask")).toBeNull();
  await userEvent.keyboard("{Control>}{Shift>}J{/Shift}{/Control}");
  expect(await row("ask")).toHaveAttribute("aria-current", "true");
  expect(within(list()).getByText("새 항목 1개")).toBeVisible();
  expect(within(list()).queryByText("작업 later")).toBeNull();
  expect(
    within(list())
      .getAllByText(/^작업 (old|new|ask)$/)
      .map((title) => title.textContent),
  ).toEqual(["작업 old", "작업 new", "작업 ask"]);
});

test("the_next_waiting_ignores_the_filter", async () => {
  await renderAgents([task("r1"), { ...task("w1", "waiting"), profile: "codex" }]);
  await row("r1");
  await userEvent.selectOptions(within(list()).getByLabelText("도구 필터"), "claude");
  expect(within(list()).queryByText("작업 w1")).toBeNull();
  await userEvent.keyboard("{Control>}{Shift>}J{/Shift}{/Control}");
  expect(shown()).toEqual({ kind: "agent", id: "w1" });
  expect(within(list()).getByLabelText("도구 필터")).toHaveValue("claude");
});
