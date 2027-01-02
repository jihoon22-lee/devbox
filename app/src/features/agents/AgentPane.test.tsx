import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLayout } from "../../shell/layout";
import { activeSource } from "../../shell/startSource";
import { activateTab } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { changeLayout, resetWorkbench, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { BottomTerminal, forgetBottomPress } from "../terminal/BottomTerminal";
import { forgetShellPlaces } from "../terminal/shown";
import { useDrafts, useSending } from "./detail/drafts";
import { task } from "./test-fixtures";
import { renderAgents, settle } from "./test-panes";
import { useAgentsUi } from "./ui";

const view = vi.hoisted(() => ({ requests: [] as unknown[] }));
// As the real one: a new request takes the focus, unless the screen says it is no longer wanted.
vi.mock("../terminal/TerminalView", async () => {
  const { useEffect, useRef } = await import("react");
  return {
    TerminalView: (props: { id: string; focusRequest?: number; mayFocus?: () => boolean }) => {
      view.requests.push(props.focusRequest);
      const area = useRef<HTMLTextAreaElement>(null);
      const may = useRef(props.mayFocus);
      may.current = props.mayFocus;
      useEffect(() => {
        if (props.focusRequest !== undefined && (may.current?.() ?? true)) area.current?.focus();
      }, [props.focusRequest]);
      return <textarea ref={area} data-testid={`view-${props.id}`} />;
    },
  };
});

beforeEach(() => {
  resetWorkbench();
  forgetShellPlaces();
  forgetBottomPress();
  localStorage.clear();
  view.requests = [];
  useDrafts.setState({ text: {}, revisions: {} });
  useSending.setState({ keys: {} });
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
  prefix: "",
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
  act(() => useAgentsUi.getState().setDetailTab("a1", "instructions"));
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

const ended = {
  재개: { state: { ...task("a1", "idle"), toolExited: true }, method: "agents.resume" },
  "새 대화로 시작": {
    state: { ...task("a1", "review"), toolExited: true, reason: "claude_conversation_missing" },
    method: "agents.recover_conversation",
  },
} as const;

/** The task on another detail tab, its button pressed and not yet answered. */
async function pressed(button: keyof typeof ended) {
  const { state, method } = ended[button];
  const { wire } = await renderAgents([state, task("b2", "idle")], { around: <Bottom /> });
  act(() => useAgentsUi.getState().setDetailTab("a1", "instructions"));
  await open("a1");
  const press = await within(await detail()).findByRole("button", { name: button });
  await waitFor(() => expect(press).toBeEnabled());
  await userEvent.click(press);
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  const answer = async () => {
    await act(async () => wire.reply(method, task("a1", "running")));
    await settle();
  };
  return { answer };
}

test.each(["재개", "새 대화로 시작"] as const)("[%s] shows the terminal and takes the focus there", async (button) => {
  const { answer } = await pressed(button);
  expect(screen.getByRole("tab", { name: "터미널" })).toHaveAttribute("aria-selected", "true");
  await answer();
  await waitFor(() => expect(screen.getByTestId("view-t")).toHaveFocus());
});

test.each(["재개", "새 대화로 시작"] as const)(
  "a late [%s] answer moves nothing once the user is in another pane",
  async (button) => {
    const { answer } = await pressed(button);
    await open("b2", { place: "right" });
    const pane = document.querySelector<HTMLElement>('[data-pane-target="agent:b2"]')!;
    const other = await within(pane).findByRole("textbox", { name: "에이전트에게 보낼 지시" });
    await userEvent.click(other);
    await answer();
    expect(other).toHaveFocus();
  },
);

test("a late [재개] answer neither takes the shell back nor the focus from a hidden tab", async () => {
  const { answer } = await pressed("재개");
  await away();
  localStorage.setItem("devbox.bottomTerminal.none", "t");
  await act(async () => useLayout.setState({ bottomOpen: true, bottomTab: "terminal" }));
  const shell = await screen.findByTestId("view-t");
  const held = document.activeElement;
  await answer();
  expect(screen.getByTestId("view-t")).toBe(shell);
  expect(document.activeElement).toBe(held);
  // Back by the tab itself: opening the task again would be the user asking for the shell.
  const tab = useWorkbench.getState().layout.tabs[0]!.id;
  act(() => void changeLayout((layout) => activateTab(layout, tab)));
  expect(await detail()).toHaveTextContent("하단 터미널에서 보고 있습니다");
});

test("an instruction on its way stays unsendable over a look at another tab", async () => {
  const { wire } = await renderAgents([task("a1", "idle")]);
  await open("a1");
  await userEvent.type(await compose(), "한 번만");
  const send = () => screen.findByRole("button", { name: /^보내기/ });
  await waitFor(async () => expect(await send()).toBeEnabled());
  await userEvent.click(await send());
  await waitFor(() => expect(wire.requests("agents.send")).toHaveLength(1));
  await away();
  await open("a1");
  expect(await compose()).toHaveValue("한 번만");
  expect(await send()).toBeDisabled();
  await userEvent.type(await compose(), "{Control>}{Enter}{/Control}");
  expect(wire.requests("agents.send")).toHaveLength(1);
  await act(async () => wire.reply("agents.send", task("a1", "running")));
  await settle();
  expect(await compose()).toHaveValue("");
  await userEvent.type(await compose(), "다음");
  expect(await send()).toBeEnabled();
});

test("a merge confirmation stays bound to its task and snapshot while the file pane beside it changes", async () => {
  const { wire } = await renderAgents([task("a1", "review")]);
  wire.handlers["agents.changes"] = () => changes;
  const file = (path: string) => ({ kind: "document", root: "a", path }) as const;
  await open("a1");
  await userEvent.click(await screen.findByRole("tab", { name: "변경" }));
  await act(async () => void openTarget(file("one.txt"), { place: "right" }));
  await userEvent.click(await within(await detail()).findByRole("button", { name: /^병합/ }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "커밋 하나로 합쳐 병합" }));
  await userEvent.click(await screen.findByRole("button", { name: "내용 확인" }));
  const confirmation = () => screen.getByRole("dialog", { name: /^main에 병합/ });
  await waitFor(() => expect(confirmation()).toHaveTextContent("HEAD h"));
  const shown = confirmation().textContent;
  // What was read at the confirmation is not what the branch holds any more.
  wire.handlers["agents.changes"] = () => ({ ...changes, headOid: "h2", baseOid: "b2" });

  await act(async () => void openTarget(file("two.txt"), { place: "right" }));
  await act(async () => void (await closeTargets([targetKey(file("one.txt"))])));
  // A changed file of the task has its changes read again.
  const reads = wire.requests("agents.changes").length;
  const subscription = wire.sent.filter((message) => message.topic === "agents.changed").at(-1)!;
  await act(async () =>
    wire.deliver({ type: "event", subId: subscription.id, rev: "2", payload: { rev: "2", id: "a1" } }),
  );
  await waitFor(() => expect(wire.requests("agents.changes").length).toBeGreaterThan(reads));
  await settle();

  expect(confirmation().textContent).toBe(shown);
  await userEvent.click(within(confirmation()).getByRole("button", { name: /^main에 병합/ }));
  await waitFor(() => expect(wire.requests("agents.merge")).toHaveLength(1));
  expect(wire.request("agents.merge").params).toMatchObject({ id: "a1", expect: { headOid: "h", baseOid: "b" } });
});
