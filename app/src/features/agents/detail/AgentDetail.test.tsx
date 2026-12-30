import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { activeSource } from "../../../shell/startSource";
import { TooltipProvider } from "../../../ui";
import buttonStyles from "../../../ui/Button.module.css";
import { PaneContext } from "../../../workbench/pane";
import { ProjectDataProvider } from "../../projects/ProjectData";
import { ProjectWire } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { useAgentsData } from "../hooks";
import { task } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { AgentDetail } from "./AgentDetail";
import { useDrafts } from "./drafts";

vi.mock("../../terminal/TerminalView", () => import("./test-terminal"));

const WAITING = "에이전트가 터미널에서 선택을 기다리는 동안에는 보낼 수 없습니다.";
function Detail() {
  const data = useAgentsData();
  return <AgentDetail id="w" data={data} />;
}
async function show(state: ReturnType<typeof task>["state"], focusRequest?: number) {
  const wire = new ProjectWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <PaneContext.Provider value={{ active: true, focusRequest, holdsFocus: () => true }}>
              <Detail />
            </PaneContext.Provider>
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await act(async () => wire.reply("agents.get", task("w", state)));
  // The composer takes input only while the task's terminal is alive.
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(0));
  await act(async () =>
    wire.reply("terminal.list", {
      rev: "1",
      items: [
        {
          id: "t",
          projectId: "a",
          title: "agent",
          cwd: "/fixture",
          kind: "agent",
          alive: true,
          command: "x",
          createdMs: 1,
        },
      ],
    }),
  );
  const box = await screen.findByLabelText("에이전트에게 보낼 지시");
  await waitFor(() => expect(box).toBeEnabled());
  return { wire, box };
}
beforeEach(() => {
  useDrafts.setState({ text: {} });
  useAgentsUi.setState({ detailTabs: {} });
});
afterEach(cleanup);

test("the first terminal response takes focus even after pane request one", async () => {
  const { box } = await show("waiting", 1);
  const terminal = await screen.findByTestId("terminal");
  expect(terminal).toHaveFocus();
  box.focus();
  expect(box).toHaveFocus();
  await userEvent.click(screen.getByRole("button", { name: "터미널에서 응답" }));
  expect(terminal).toHaveFocus();
});

test("a waiting task keeps the draft, sends nothing and points to its terminal, which the button then focuses", async () => {
  const { wire, box } = await show("waiting");
  fireEvent.change(box, { target: { value: "승인 화면에 들어가면 안 되는 지시" } });
  expect(screen.getByText(WAITING)).toBeInTheDocument();
  expect(screen.getByRole("button", { name: /^보내기/ })).toBeDisabled();
  fireEvent.keyDown(box, { key: "Enter", ctrlKey: true });
  fireEvent.submit(box.closest("form")!);
  await act(async () => {});
  expect(wire.requests("agents.send")).toHaveLength(0);
  expect(box).toHaveValue("승인 화면에 들어가면 안 되는 지시");
  // The terminal tab is open, but nothing has asked it for focus yet.
  expect(screen.getByTestId("terminal")).toHaveAttribute("data-focus-request", "none");
  await userEvent.click(screen.getByRole("button", { name: "터미널 보기" }));
  expect(screen.getByTestId("terminal")).toHaveAttribute("data-focus-request", "1");
  await userEvent.click(screen.getByRole("button", { name: "터미널 보기" }));
  expect(screen.getByTestId("terminal")).toHaveAttribute("data-focus-request", "2");
});

test("from another tab the button opens the terminal with a focus request, which a tab picked by hand does not carry", async () => {
  await show("waiting");
  await userEvent.click(screen.getByRole("tab", { name: "변경" }));
  expect(screen.queryByTestId("terminal")).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "터미널 보기" }));
  expect(screen.getByTestId("terminal")).toHaveAttribute("data-focus-request", "1");
  // Leaving and coming back by hand is an ordinary tab change: the terminal does not grab focus.
  await userEvent.click(screen.getByRole("tab", { name: "변경" }));
  await userEvent.click(screen.getByRole("tab", { name: "터미널" }));
  expect(screen.getByTestId("terminal")).toHaveAttribute("data-focus-request", "none");
});

test("waiting_primary_action_opens_and_focuses_terminal_without_sending", async () => {
  const { wire, box } = await show("waiting");
  fireEvent.change(box, { target: { value: "승인 화면에 들어가면 안 되는 지시" } });
  // One primary action: the answer is in the terminal, so [보내기] no longer looks like the way forward.
  const respond = screen.getByRole("button", { name: "터미널에서 응답" });
  expect(respond).toHaveClass(buttonStyles.primary as string);
  expect(screen.getByRole("button", { name: /^보내기/ })).not.toHaveClass(buttonStyles.primary as string);
  expect(screen.queryByRole("button", { name: "이어서 지시" })).toBeNull();
  // The warning names what to do, sits above the action row and leaves the button to it.
  const warning = screen.getByText("터미널에서 선택하거나 응답해 주세요.").closest<HTMLElement>('[role="status"]')!;
  expect(within(warning).queryByRole("button")).toBeNull();
  expect(screen.getAllByRole("button", { name: "터미널에서 응답" })).toHaveLength(1);
  const row = respond.parentElement!;
  expect(row.contains(warning)).toBe(false);
  expect(warning.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await userEvent.click(screen.getByRole("tab", { name: "변경" }));
  expect(screen.queryByTestId("terminal")).toBeNull();
  await userEvent.click(respond);
  expect(screen.getByRole("tab", { name: "터미널" })).toHaveAttribute("aria-selected", "true");
  expect(screen.getByTestId("terminal")).toHaveAttribute("data-focus-request", "1");
  expect(box).toHaveValue("승인 화면에 들어가면 안 되는 지시");
  expect(wire.requests("agents.send")).toHaveLength(0);
  // A new window opens from the tab row only; [더 보기] no longer repeats it.
  expect(screen.getAllByRole("button", { name: "새 창으로" })).toHaveLength(1);
  await userEvent.click(screen.getByRole("button", { name: "더 보기" }));
  expect(await screen.findByRole("menuitem", { name: "검토 시작" })).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "새 창으로" })).toBeNull();
});

test.each(["idle", "running"] as const)(
  "with a live session, the %s state keeps [이어서 지시] and shows no terminal warning",
  async (state) => {
    await show(state);
    expect(screen.getByRole("button", { name: "이어서 지시" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "터미널에서 응답" })).toBeNull();
    expect(screen.queryByText("터미널에서 선택하거나 응답해 주세요.")).toBeNull();
    expect(screen.getByRole("button", { name: /^보내기/ })).toHaveClass(buttonStyles.primary as string);
  },
);

test("last active detail tab persists per task across remounts", async () => {
  await show("running");
  await userEvent.click(screen.getByRole("tab", { name: "지시" }));
  expect(screen.getByRole("tab", { name: "지시" })).toHaveAttribute("aria-selected", "true");
  cleanup();
  await show("running");
  expect(screen.getByRole("tab", { name: "지시" })).toHaveAttribute("aria-selected", "true");
});

test("the task's work folder is where a new shell starts, whichever tab is open", async () => {
  await show("idle");
  expect(activeSource()).toEqual({ kind: "folder", path: "/fixture/worktree" });
  await userEvent.click(screen.getByRole("tab", { name: "지시" }));
  expect(activeSource()).toEqual({ kind: "folder", path: "/fixture/worktree" });
});

test("an archived task still offers the work folder that was kept", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <Detail />
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await act(async () => wire.reply("agents.get", { ...task("w", "closed"), closedHow: "archived" }));
  await screen.findByText("목록에서 정리한 작업입니다");
  expect(activeSource()).toEqual({ kind: "folder", path: "/fixture/worktree" });
});

test("[파일] of a closed task whose work folder is gone says so and offers no reopening", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <Detail />
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await act(async () => wire.reply("agents.get", { ...task("w", "closed"), closedHow: "merged" }));
  await userEvent.click(await screen.findByRole("tab", { name: "파일" }));
  await waitFor(() => expect(wire.requests("folders.open")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("folders.open").id,
      error: { code: "folders.gone", detail: { path: "/fixture/worktree" } },
    }),
  );
  expect(await screen.findByText("작업 폴더가 없거나 열 수 없습니다.")).toBeVisible();
  expect(screen.queryByRole("button", { name: "다시 열기" })).not.toBeInTheDocument();
});
