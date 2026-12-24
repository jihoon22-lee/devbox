import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLayout } from "../../shell/layout";
import { activeSource } from "../../shell/startSource";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { BottomTerminal, forgetBottomPress } from "../terminal/BottomTerminal";
import { forgetShellPlaces } from "../terminal/shown";
import { useDrafts } from "./detail/drafts";
import { task } from "./test-fixtures";
import { renderAgents, settle } from "./test-panes";
import { useAgentsUi } from "./ui";

const view = vi.hoisted(() => ({ requests: [] as unknown[] }));
vi.mock("../terminal/TerminalView", () => ({
  TerminalView: ({ id, focusRequest }: { id: string; focusRequest?: number }) => {
    view.requests.push(focusRequest);
    return <div data-testid={`view-${id}`} />;
  },
}));

beforeEach(() => {
  resetWorkbench();
  forgetShellPlaces();
  forgetBottomPress();
  localStorage.clear();
  view.requests = [];
  useDrafts.setState({ text: {}, revisions: {} });
  useAgentsUi.setState({ detailTabs: {} });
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

const open = (id: string, options?: Parameters<typeof openTarget>[1]) =>
  act(async () => void openTarget({ kind: "agent", id }, options));
/** Another tab in front: the panes of the first one are not drawn. */
const away = () => act(async () => void openTarget({ kind: "empty", id: "away" }));
const detail = () => screen.findByRole("article", { name: "에이전트 작업 상세" });
const compose = () => screen.findByRole("textbox", { name: "에이전트에게 보낼 지시" });
const changes = {
  base: "main",
  ahead: 1,
  behind: 0,
  headOid: "h",
  baseOid: "b",
  files: [
    { path: "one.txt", oldPath: null, status: "modified", added: 1, removed: 0, binary: false },
    { path: "two.txt", oldPath: null, status: "modified", added: 1, removed: 0, binary: false },
  ],
};

test("the draft, the detail tab and the chosen file are the same after another tab", async () => {
  const { wire } = await renderAgents([task("a1", "idle")]);
  wire.handlers["agents.changes"] = () => changes;
  await open("a1");
  await userEvent.type(await compose(), "쓰던 지시");
  await userEvent.click(screen.getByRole("tab", { name: "변경" }));
  await userEvent.click(await screen.findByRole("button", { name: /two\.txt/ }));
  await away();
  expect(screen.queryByRole("article", { name: "에이전트 작업 상세" })).toBeNull();
  await open("a1");
  expect(await compose()).toHaveValue("쓰던 지시");
  expect(screen.getByRole("tab", { name: "변경" })).toHaveAttribute("aria-selected", "true");
  expect(await screen.findByRole("button", { name: /two\.txt/ })).toHaveAttribute("aria-current", "true");
});

test("why an instruction was not confirmed is kept while another tab was in front", async () => {
  const { wire } = await renderAgents([task("a1", "idle")]);
  await open("a1");
  await userEvent.type(await compose(), "다음 일");
  const send = await screen.findByRole("button", { name: /^보내기/ });
  await waitFor(() => expect(send).toBeEnabled());
  await userEvent.click(send);
  await waitFor(() => expect(wire.requests("agents.send")).toHaveLength(1));
  await away();
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.send").id,
      error: { code: "agents.delivery_unknown" },
    }),
  );
  await settle();
  await open("a1");
  expect(await compose()).toHaveValue("");
  expect(await within(await detail()).findByRole("alert")).toHaveTextContent("전달");
  await userEvent.type(await compose(), "다시{Control>}{Enter}{/Control}");
  await waitFor(() => expect(wire.requests("agents.send")).toHaveLength(2));
  expect(within(await detail()).queryByRole("alert")).toBeNull();
});

test("a failed action is shown to whoever comes back to the pane", async () => {
  const { wire } = await renderAgents([{ ...task("a1", "review"), toolExited: true }]);
  await open("a1");
  const reflect = await screen.findByRole("button", { name: "기준 반영" });
  await waitFor(() => expect(reflect).toBeEnabled());
  await userEvent.click(reflect);
  await waitFor(() => expect(wire.requests("agents.rebase")).toHaveLength(1));
  await away();
  await act(async () => wire.fail("agents.rebase"));
  await settle();
  await open("a1");
  expect(await detail()).toHaveTextContent("예상하지 못한 문제가 생겼습니다");
});

test("a shell shown beside its task is named there, and the terminal tab takes the pane's focus", async () => {
  await renderAgents([task("a1", "running")]);
  useDrafts.getState().set("a1", "쓰던 지시");
  await open("a1");
  await screen.findByTestId("view-t");
  await waitFor(() => expect(view.requests.at(-1)).toEqual(expect.any(Number)));
  expect(await compose()).not.toHaveFocus();
  await act(async () => void openTarget({ kind: "terminal", id: "t" }, { place: "right" }));
  expect(await detail()).toHaveTextContent("다른 칸에서 보고 있습니다");
  expect(screen.getAllByTestId("view-t")).toHaveLength(1);
});

test("only the active pane offers its folder to what is started next", async () => {
  await renderAgents([
    { ...task("a1"), workdir: "/w/a1" },
    { ...task("b2"), workdir: "/w/b2" },
  ]);
  await open("a1");
  await open("b2", { place: "right" });
  await waitFor(() => expect(screen.getAllByRole("article")).toHaveLength(2));
  expect(activeSource()).toEqual({ kind: "folder", path: "/w/b2" });
  const first = screen.getAllByRole("article")[0]!;
  await act(async () => fireEvent.focus(first.closest("[data-pane-target]")!));
  await act(async () => (first.closest("[data-pane-target]") as HTMLElement).focus());
  expect(activeSource()).toEqual({ kind: "folder", path: "/w/a1" });
});

test("a merge confirmation prepared for one task does not open over another", async () => {
  const { wire } = await renderAgents([task("a1", "review"), task("b2", "review")]);
  await open("a1", { place: "preview" });
  await userEvent.click(await screen.findByRole("button", { name: /^더 보기/ }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "폐기" }));
  await waitFor(() => expect(wire.requests("agents.discard_check")).toHaveLength(1));
  // Over its own task it is up while the check runs.
  expect(await screen.findByRole("dialog")).toBeVisible();
  await open("b2", { place: "preview" });
  await act(async () => wire.fail("agents.discard_check"));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(await detail()).toHaveTextContent("작업 b2");
});

/** The bottom panel as the shell of the window draws it. */
function Bottom() {
  return useLayout((state) => state.bottomOpen) ? <BottomTerminal /> : null;
}

/** The terminal pane beside the task, or the bottom panel: where the shell is before the task is opened. */
async function shownElsewhere(where: "a terminal pane" | "the bottom panel") {
  localStorage.setItem("devbox.bottomTerminal.none", "t");
  useLayout.setState({ bottomOpen: where === "the bottom panel", bottomTab: "terminal" });
  await renderAgents([task("a1", "running")], { around: <Bottom /> });
  if (where === "a terminal pane") await act(async () => void openTarget({ kind: "terminal", id: "t" }));
  await screen.findByTestId("view-t");
}
const inTask = async () => (await detail()).contains(screen.getByTestId("view-t"));

test.each(["a terminal pane", "the bottom panel"] as const)(
  "a task opened from the list takes its shell from %s",
  async (where) => {
    await shownElsewhere(where);
    await open("a1", { place: "preview" });
    await waitFor(async () => expect(await inTask()).toBe(true));
    expect(screen.getAllByTestId("view-t")).toHaveLength(1);
  },
);

test.each(["a terminal pane", "the bottom panel"] as const)(
  "a task opened again takes its shell back from %s",
  async (where) => {
    await renderAgents([task("a1", "running")], { around: <Bottom /> });
    await open("a1");
    await screen.findByTestId("view-t");
    localStorage.setItem("devbox.bottomTerminal.none", "t");
    if (where === "a terminal pane")
      await act(async () => void openTarget({ kind: "terminal", id: "t" }, { place: "right" }));
    else await act(async () => useLayout.setState({ bottomOpen: true, bottomTab: "terminal" }));
    await waitFor(async () => expect(await detail()).toHaveTextContent("보고 있습니다"));
    await open("a1");
    await waitFor(async () => expect(await inTask()).toBe(true));
  },
);

test("a task opened on another detail tab leaves the shell until its terminal tab is pressed", async () => {
  await shownElsewhere("a terminal pane");
  useAgentsUi.getState().setDetailTab("a1", "instructions");
  await open("a1", { place: "right" });
  await detail();
  expect((await detail()).contains(screen.getByTestId("view-t"))).toBe(false);
  await userEvent.click(screen.getByRole("tab", { name: "터미널" }));
  expect(await inTask()).toBe(true);
});

test("the terminal tab takes the shell back for a pane that showed it before", async () => {
  await renderAgents([task("a1", "running")]);
  await open("a1");
  await screen.findByTestId("view-t");
  await userEvent.click(screen.getByRole("tab", { name: "지시" }));
  await act(async () => void openTarget({ kind: "terminal", id: "t" }, { place: "right" }));
  expect((await detail()).contains(screen.getByTestId("view-t"))).toBe(false);
  await userEvent.click(within(await detail()).getByRole("tab", { name: "터미널" }));
  expect(await inTask()).toBe(true);
});
