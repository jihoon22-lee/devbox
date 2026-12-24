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
