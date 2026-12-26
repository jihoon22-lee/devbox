import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useParts } from "../chat/parts/parts";
import { forgetCheck } from "../chat/recordCheck";
import { forgetWindow } from "../chat/submission";
import { history, mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { forgetChanges } from "../chat/useConfigure";
import { draftOf, useDrafts } from "../detail/drafts";
import { chatTask, conversation, task } from "../test-fixtures";
import { renderAgents } from "../test-panes";
import { useAgentsUi } from "../ui";
import { MoveNotices, useMoves } from "./MoveNotices";

vi.mock("../../terminal/TerminalView", () => ({
  TerminalView: ({ focusRequest }: { focusRequest?: number }) => (
    <div data-testid="shell" data-focus-request={focusRequest ?? "none"} />
  ),
}));

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  resetWorkbench();
  forgetWindow();
  forgetChanges();
  forgetCheck("c");
  forgetCheck("going");
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {} });
  useParts.setState({ parts: {} });
  useMoves.setState({ notices: [] });
  useAgentsUi.setState({ detailTabs: {} });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});
const move = "터미널로 옮기기";
const button = (name: string) => screen.getByRole("button", { name });
async function ask(
  wire: Pick<import("../../projects/test-wire").ProjectWire, "requests" | "reply">,
  chosenPermission?: string,
) {
  fireEvent.keyDown(await screen.findByRole("button", { name: "대화 메뉴" }), { key: "Enter" });
  await waitFor(() => expect(wire.requests("agents.terminal_plan")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.terminal_plan", {
      used: true,
      plan: "first",
      generation: 1,
      settingsVersion: 0,
      rights: [],
      rightsKnown: true,
      chosenPermission,
      uncarriedPermission: chosenPermission,
    }),
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: /터미널에서 계속/ }));
  await screen.findByText("이 대화를 터미널로 옮길까요?");
}

test("the shell is asked for focus and a failed copy keeps the returned words", async () => {
  const tasks: ReturnType<typeof task>[] = [chatTask("going")];
  const { wire } = await renderAgents(tasks);
  wire.handlers["agents.timeline"] = () => history;
  wire.handlers["agents.conversation"] = () => conversation("going");
  const writeText = vi.fn().mockRejectedValueOnce(new Error()).mockResolvedValueOnce(undefined);
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  await act(async () => void openTarget({ kind: "agent", id: "going" }));
  await screen.findByText("처음");
  await ask(wire);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  const moved = { ...task("going"), wasChat: true };
  tasks[0] = moved;
  await act(async () =>
    wire.reply("agents.to_terminal", { task: moved, withdrawn: [{ type: "text", text: "뒤에 올 글" }] }),
  );
  expect(await screen.findByRole("tab", { name: "터미널", selected: true })).toBeVisible();
  expect(await screen.findByTestId("shell")).not.toHaveAttribute("data-focus-request", "none");
  fireEvent.click(button("복사"));
  await screen.findByText("글을 복사하지 못했습니다.");
  expect(screen.getByText("뒤에 올 글", { selector: "pre" })).toBeVisible();
  fireEvent.click(button("다시 시도"));
  await waitFor(() => expect(screen.queryByText("취소한 전송 예약")).toBeNull());
  expect(writeText).toHaveBeenLastCalledWith("뒤에 올 글");
  expect(draftOf("going").text).toBe("뒤에 올 글");
});

test("a late move leaves its words even after deletion", async () => {
  const wire = await mountTab({
    tool: "opencode",
    chosen: { permission: "ask" },
    permissions: [{ value: "ask", label: "실행 전에 묻기", note: "" }],
  });
  await ask(wire, "ask");
  expect(screen.getByRole("dialog")).toHaveTextContent("실행 전에 묻기");
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  wire.show(<MoveNotices />);
  act(() => useParts.getState().forget(["c"]));
  await act(async () =>
    wire.reply("agents.to_terminal", {
      task: task("c"),
      withdrawn: [{ type: "text", text: "뒤늦은 글" }],
      uncarriedPermission: "ask",
    }),
  );
  expect(await screen.findByText("뒤늦은 글")).toBeVisible();
  expect(screen.getByText(/넘기지 못했습니다/)).toHaveTextContent("실행 전에 묻기");
  expect(draftOf("c").text).toBe("");
});
