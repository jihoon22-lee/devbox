import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { TooltipProvider } from "../../ui";
import { Area } from "../../workbench/Area";
import { LIMITS } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { Wired } from "../../workbench/test-kinds";
import { moveSections } from "../../workbench/test-moved";
import { AgentDataProvider } from "../agents/AgentData";
import { task } from "../agents/test-fixtures";
import { ProjectWire } from "../projects/test-wire";
import { NotificationCenter, relativeTime } from "./NotificationCenter";
import { useNotifications } from "./store";

afterEach(() => {
  cleanup();
  useNotifications.getState().clear();
  useNotifications.getState().clearIdleSnooze();
});
function setup() {
  const router = buildRouter(
    { frame: () => <NotificationCenter />, pages: {}, settings: () => null, popouts: [] },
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
  expect(router.state.location.search).toMatchObject({
    id: "a",
    view: "list",
    gateway: "ws://fixture",
    renderer: "dom",
  });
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
test("relative times clamp future timestamps and display minute, hour and day", () => {
  expect(relativeTime(2, 1)).toBe("방금");
  expect(relativeTime(0, 120_000)).toBe("2분 전");
  expect(relativeTime(0, 3600_000)).toBe("1시간 전");
  expect(relativeTime(0, 86400_000)).toBe("1일 전");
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
    { frame: () => <NotificationCenter />, pages: {}, settings: () => null, popouts: [] },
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
      settings: () => null,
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
      settings: () => null,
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
