import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { TooltipProvider } from "../../ui";
import { Area } from "../../workbench/Area";
import { activePane, LIMITS } from "../../workbench/layout";
import { applyLink, readLink } from "../../workbench/links";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { Wired } from "../../workbench/test-kinds";
import { moveSections } from "../../workbench/test-moved";
import { AgentDataProvider } from "../agents/AgentData";
import { askForRequest, useRequested } from "../agents/chat/requested";
import { fakeLayout } from "../agents/chat/test-layout";
import { answerRow, requestRow, sizedList } from "../agents/chat/testing";
import { chatTask, conversation, task } from "../agents/test-fixtures";
import { renderAgents, settle } from "../agents/test-panes";
import { useAgentsUi } from "../agents/ui";
import { ProjectWire } from "../projects/test-wire";
import { NotificationCenter } from "./NotificationCenter";
import { useNotifications } from "./store";

afterEach(() => {
  cleanup();
  useNotifications.getState().clear();
  useNotifications.getState().clearIdleSnooze();
  resetWorkbench();
});
function setup() {
  const router = buildRouter(
    { frame: () => <NotificationCenter />, pages: {}, popouts: [] },
    createMemoryHistory({ initialEntries: ["/notes?gateway=ws%3A%2F%2Ffixture&renderer=dom"] }),
  );
  render(<RouterProvider router={router} />);
  return router;
}
test("bell opens a keyboard popover; target activation reads only its notice, closes and preserves connection", async () => {
  act(() => {
    useNotifications.getState().push({
      key: "a",
      kind: "agent",
      title: "작업 A",
      body: "needs Bash",
      target: { to: "/agents", search: { id: "a", view: "list" } },
    });
    useNotifications.getState().push({ key: "b", kind: "error", title: "오류", body: "details" });
  });
  const router = setup();
  const bell = await screen.findByRole("button", { name: "알림 2개" });
  act(() => bell.focus());
  await userEvent.keyboard("{Enter}");
  expect(await screen.findByRole("dialog")).toHaveTextContent("needs Bash");
  expect(screen.getAllByText("방금")).toHaveLength(2);
  await userEvent.click(screen.getByRole("button", { name: /작업 A/ }));
  await waitFor(() => expect(router.state.location.pathname).toBe("/agents"));
  expect(router.state.location.search).toMatchObject({ gateway: "ws://fixture", renderer: "dom" });
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "a" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(useNotifications.getState().unread).toBe(1);
});
test("all read and clear keep the center open; escape closes and returns focus", async () => {
  useNotifications.getState().push({ key: "a", kind: "error", title: "오류", body: "" });
  setup();
  const bell = await screen.findByRole("button", { name: "알림 1개" });
  await userEvent.click(bell);
  fireEvent.click(await screen.findByRole("button", { name: "모두 읽음" }));
  expect(useNotifications.getState().unread).toBe(0);
  expect(screen.getByRole("dialog")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "비우기" }));
  expect(screen.getByText("알림이 없습니다")).toBeInTheDocument();
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(bell).toHaveFocus();
});
test("안 읽은 알림에만 '읽지 않음' 표시가 있다", async () => {
  act(() => {
    useNotifications.getState().push({ key: "a", kind: "error", title: "안읽음", body: "" });
    useNotifications.getState().push({ key: "b", kind: "error", title: "읽음", body: "" });
    useNotifications.getState().markRead("b");
  });
  setup();
  await userEvent.click(await screen.findByRole("button", { name: /^알림/ }));
  expect(screen.getByRole("button", { name: /안읽음/ })).toHaveAccessibleName(/^읽지 않음/);
  expect(screen.getByRole("button", { name: /^읽음/ })).not.toHaveAccessibleName(/읽지 않음/);
  expect(screen.getAllByRole("img", { name: "읽지 않음" })).toHaveLength(1);
});

test("an existing generic exit notice shows the current diagnosis for the same task", async () => {
  const wire = new ProjectWire();
  const router = buildRouter(
    { frame: () => <NotificationCenter />, pages: {}, popouts: [] },
    createMemoryHistory({ initialEntries: ["/notes"] }),
  );
  useNotifications
    .getState()
    .push({ key: "agent:a", id: "a", kind: "agent", title: "작업 A · 실패", body: "Claude Code — exit:1" });
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <RouterProvider router={router} />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.list", { rev: "1", items: [{ ...task("a", "failed"), reason: "claude_conversation_missing" }] }),
  );
  await userEvent.click(await screen.findByRole("button", { name: "알림 1개" }));
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "현재 작업 · 이 작업에서 재개할 Claude Code 대화 기록을 찾지 못했습니다.",
  );
});

test("notification center toggles 30-minute idle snooze and markReadIfUnchanged guards newer items", async () => {
  setup();
  await userEvent.click(await screen.findByRole("button", { name: "알림 0개" }));
  await userEvent.click(await screen.findByRole("button", { name: "다음 지시 대기 알림 30분 끄기" }));
  expect(useNotifications.getState().idleSnoozeUntilMs).toBeGreaterThan(Date.now());
  await userEvent.click(await screen.findByRole("button", { name: /다음 지시 대기 알림 다시 켜기/ }));
  expect(useNotifications.getState().idleSnoozeUntilMs).toBe(0);
  // Timestamp guard prevents native activation from clearing a newer attention notice.
  act(() => {
    useNotifications.getState().push({ key: "agent:x", id: "x", kind: "agent", title: "작업 X", body: "older" });
  });
  const firstAt = useNotifications.getState().items[0]!.atMs;
  act(() => useNotifications.getState().markReadIfUnchanged("agent:x", firstAt - 1));
  expect(useNotifications.getState().unread).toBe(1);
  act(() => useNotifications.getState().markReadIfUnchanged("agent:x", firstAt));
  expect(useNotifications.getState().unread).toBe(0);
});

test("a notice of a moved section opens its pane, which keeps the focus after the center closes", async () => {
  resetWorkbench();
  const restore = moveSections("/runs");
  useNotifications.getState().push({
    key: "run",
    kind: "run",
    title: "예약 실행 실패",
    body: "",
    target: { to: "/runs", search: { projectId: "p", runId: "r1" } },
  });
  const router = buildRouter(
    {
      frame: () => (
        <Wired>
          <TooltipProvider>
            <NotificationCenter />
            <Area />
          </TooltipProvider>
        </Wired>
      ),
      pages: {},
      popouts: [],
    },
    createMemoryHistory({ initialEntries: ["/runs"] }),
  );
  render(<RouterProvider router={router} />);
  await userEvent.click(await screen.findByRole("button", { name: "알림 1개" }));
  await userEvent.click(await screen.findByRole("button", { name: /예약 실행 실패/ }));
  expect(screen.queryByRole("dialog")).toBeNull();
  await waitFor(() => expect(document.querySelector('[data-pane-target="run:r1"]')).toHaveFocus());
  await act(() => new Promise((done) => setTimeout(done)));
  expect(document.querySelector('[data-pane-target="run:r1"]')).toHaveFocus();
  expect(router.state.location.search).not.toHaveProperty("runId");
  cleanup();
  restore();
  resetWorkbench();
});

test("a notice a limit refuses hands the focus back to the bell", async () => {
  resetWorkbench();
  const restore = moveSections("/runs");
  for (let index = 0; index < LIMITS.tabs; index += 1) openTarget({ kind: "run", id: `t${index}` });
  useNotifications.getState().push({
    key: "run",
    kind: "run",
    title: "예약 실행 실패",
    body: "",
    target: { to: "/runs", search: { projectId: "p", runId: "r1" } },
  });
  const router = buildRouter(
    {
      frame: () => (
        <Wired>
          <TooltipProvider>
            <NotificationCenter />
            <Area />
          </TooltipProvider>
        </Wired>
      ),
      pages: {},
      popouts: [],
    },
    createMemoryHistory({ initialEntries: ["/runs"] }),
  );
  render(<RouterProvider router={router} />);
  const bell = await screen.findByRole("button", { name: "알림 1개" });
  await userEvent.click(bell);
  await userEvent.click(await screen.findByRole("button", { name: /예약 실행 실패/ }));
  await waitFor(() => expect(screen.getByRole("button", { name: "알림 0개" })).toHaveFocus());
  cleanup();
  restore();
  resetWorkbench();
});

describe("a notice of a conversation leads to its request", () => {
  const OVER = "알림의 요청은 이미 끝났습니다";
  const done = { type: "answered", answer: { type: "choice", choice: "refuse" } } as const;
  beforeEach(() => {
    resetWorkbench();
    localStorage.clear();
    useAgentsUi.setState({ detailTabs: {}, creating: false });
    fakeLayout();
    sizedList({ width: 800, height: 600, row: 100 });
  });

  /** Two waiting tasks of one name. `open`: the places of the requests that wait in both. */
  async function mount(open: number[]) {
    const tasks = ["a", "b"].map((id) => ({ ...chatTask(id, "waiting"), title: "같은 이름" }));
    const { wire } = await renderAgents(tasks, { around: <NotificationCenter /> });
    const rows = [1, 2, 3, 4, 5, 6, 7, 8].map((at) =>
      at === 3 || at === 7 ? requestRow(at, open.includes(at) ? undefined : done) : answerRow(at),
    );
    wire.handlers["agents.timeline"] = () => ({ items: rows, change: 1, more: false });
    wire.handlers["agents.conversation"] = ({ id }) => conversation(id as string, { requests: open });
    return wire;
  }
  const notify = (id: string, body: string, request?: number) =>
    act(() =>
      useNotifications.getState().push({
        key: `agent:${id}`,
        id,
        kind: "agent",
        title: "같은 이름",
        body,
        request,
        target: { to: "/agents", search: { id, view: "list" } },
      }),
    );
  const pressNotice = async (body: RegExp) => {
    await userEvent.click(screen.getByRole("button", { name: /^알림 \d+개$/ }));
    await userEvent.click(await screen.findByRole("button", { name: body }));
  };
  const chat = (id: string) => document.querySelector<HTMLElement>(`[data-chat="${id}"]`);
  const row = (id: string, at: number) => chat(id)?.querySelector(`[data-row="${at}"]`);
  const editor = () => screen.findByRole("textbox", { name: "에이전트에게 보낼 지시" });
  const requested = (id: string) => renderHook(() => useRequested(id)).result.current;

  test("two_tasks_with_one_name", async () => {
    const wire = await mount([3, 7]);
    useAgentsUi.setState({ detailTabs: { b: "files" } });
    notify("a", "첫째의 승인", 3);
    notify("b", "둘째의 승인", 7);
    await pressNotice(/둘째의 승인/);
    await waitFor(() => expect(row("b", 7)).toHaveFocus());
    expect(requested("a")).toBeUndefined();
    expect(requested("b")).toBeUndefined();
    expect(chat("a")).toBeNull();
    expect(screen.queryByText(OVER)).not.toBeInTheDocument();
    // Once gone there it is not gone to again: the task is written in as usual.
    act(() => void openTarget({ kind: "agent", id: "a" }));
    await waitFor(async () => expect(await editor()).toHaveFocus());
    act(() => void openTarget({ kind: "agent", id: "b" }));
    await waitFor(async () => expect(await editor()).toHaveFocus());
    expect(wire.requests("agents.respond")).toHaveLength(0);
  });

  test("a_settled_notice_goes_to_no_other_request", async () => {
    await mount([7]);
    notify("a", "승인", 3);
    await pressNotice(/승인/);
    expect(await screen.findByText(OVER)).toBeInTheDocument();
    await waitFor(() => expect(row("a", 3)).toBeInTheDocument());
    await act(() => new Promise((done) => setTimeout(done, 300)));
    expect(row("a", 7)?.contains(document.activeElement)).toBe(false);
    expect(await editor()).not.toHaveFocus();
    fireEvent.keyDown(document.body, { key: "x" });
    expect(screen.queryByText(OVER)).not.toBeInTheDocument();
  });

  test("of which the row is gone too", async () => {
    await mount([7]);
    notify("a", "승인", 40);
    await pressNotice(/승인/);
    expect(await screen.findByText(OVER)).toBeInTheDocument();
    fireEvent.pointerDown(document.body);
    expect(screen.queryByText(OVER)).not.toBeInTheDocument();
  });

  test("a notice without one only opens the task", async () => {
    await mount([3]);
    notify("a", "쉬는 중");
    await pressNotice(/쉬는 중/);
    await waitFor(async () => expect(await editor()).toHaveFocus());
    expect(screen.queryByText(OVER)).not.toBeInTheDocument();
  });

  test("Ctrl+Shift+J goes to the card as well", async () => {
    await mount([3]);
    notify("a", "승인", 3);
    fireEvent.keyDown(document.body, { code: "KeyJ", key: "J", ctrlKey: true, shiftKey: true });
    await waitFor(() => expect(row("a", 3)).toHaveFocus());
  });

  test("one that came while a new task was written waits until its tab is chosen", async () => {
    await mount([3]);
    notify("b", "승인", 3);
    act(() => void openTarget({ kind: "agent", id: "a" }));
    await waitFor(async () => expect(await editor()).toHaveFocus());
    act(() => useAgentsUi.setState({ creating: true }));
    const typing = (await screen.findAllByRole("textbox"))[0]!;
    typing.focus();
    // As the native host asks for it.
    act(() => {
      applyLink(readLink("/agents", { id: "b" })!, { outside: true });
      askForRequest("b");
    });
    await settle();
    expect(typing).toHaveFocus();
    expect(chat("b")).toBeNull();
    act(() => useAgentsUi.setState({ creating: false }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    act(() => void openTarget({ kind: "agent", id: "b" }));
    await waitFor(() => expect(row("b", 3)).toHaveFocus());
  });

  describe("whose task is in front of the user", () => {
    /** As the native host asks for it, with the form of a new task open over task `a`. */
    async function behindForm() {
      act(() => useAgentsUi.setState({ creating: true }));
      const typing = (await screen.findAllByRole("textbox")).find((each) => each.closest('[role="dialog"]'))!;
      typing.focus();
      act(() => {
        expect(applyLink(readLink("/agents", { id: "a" })!, { outside: true })).toBe(false);
        askForRequest("a");
      });
      await act(() => new Promise((done) => setTimeout(done, 300)));
      expect(typing).toHaveFocus();
      return typing;
    }
    const closeForm = async () => {
      act(() => useAgentsUi.setState({ creating: false }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    };

    test("waits behind a dialog, and then gets the focus the pane had", async () => {
      await mount([3]);
      useAgentsUi.setState({ detailTabs: { a: "files" } });
      notify("a", "승인", 3);
      act(() => void openTarget({ kind: "agent", id: "a" }));
      const pane = () => document.querySelector('[data-pane-target="agent:a"]');
      await waitFor(() => expect(pane()).toHaveFocus());
      await behindForm();
      expect(chat("a")).toBeNull();
      expect(useAgentsUi.getState().detailTabs.a).toBe("files");
      await closeForm();
      await waitFor(() => expect(row("a", 3)).toHaveFocus());
    });

    test("is not said to be over to somebody who types in a dialog", async () => {
      await mount([7]);
      notify("a", "승인", 3);
      act(() => void openTarget({ kind: "agent", id: "a" }));
      await waitFor(async () => expect(await editor()).toHaveFocus());
      const typing = await behindForm();
      fireEvent.keyDown(typing, { key: "x" });
      fireEvent.input(typing, { target: { value: "x" } });
      expect(screen.queryByText(OVER)).not.toBeInTheDocument();
      await closeForm();
      expect(await screen.findByText(OVER)).toBeInTheDocument();
    });
  });

  test("a user who left the conversation before the state could be read is not taken back", async () => {
    const wire = await mount([3]);
    delete wire.handlers["agents.conversation"];
    notify("a", "승인", 3);
    await pressNotice(/승인/);
    await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(0));
    await userEvent.click(screen.getByRole("tab", { name: "파일" }));
    expect(requested("a")).toBeUndefined();
    expect(chat("a")).toBeNull();
  });

  test("a reader who went on before the state could be read is not taken away", async () => {
    const wire = await mount([3]);
    delete wire.handlers["agents.conversation"];
    notify("a", "승인", 5);
    await pressNotice(/승인/);
    const box = await editor();
    await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(0));
    act(() => void fireEvent.compositionStart(box));
    await act(async () => wire.reply("agents.conversation", conversation("a", { requests: [3] })));
    await act(() => new Promise((done) => setTimeout(done, 300)));
    expect(screen.queryByText(OVER)).not.toBeInTheDocument();
    expect(requested("a")).toBeUndefined();
  });

  test("a user who went on to the composer keeps the focus there", async () => {
    const wire = await mount([3]);
    delete wire.handlers["agents.conversation"];
    notify("a", "승인", 3);
    await pressNotice(/승인/);
    const box = await editor();
    await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(0));
    act(() => box.focus());
    await act(async () => wire.reply("agents.conversation", conversation("a", { requests: [3] })));
    await act(() => new Promise((done) => setTimeout(done, 300)));
    expect(box).toHaveFocus();
    expect(screen.queryByText(OVER)).not.toBeInTheDocument();
  });
});
