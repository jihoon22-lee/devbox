import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useParts } from "../chat/parts/parts";
import { useQueueEdits } from "../chat/queueEditing";
import { forgetCheck } from "../chat/recordCheck";
import { forgetWindow, returning, returns } from "../chat/submission";
import { history, mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { forgetChanges } from "../chat/useConfigure";
import { draftOf, editStored, reserveMove, storeEdit, useDrafts } from "../detail/drafts";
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
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {}, moves: {}, alternatives: {} });
  useQueueEdits.setState({ edits: {} });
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
const left = "터미널로 옮긴 뒤 남은 글";

test.each(["running", "closed"] as const)("a lost reply leaves late versions available to copy (%s)", async (state) => {
  const id = "lost";
  const moved = { ...task(id, state), wasChat: true };
  useDrafts.getState().set(id, "터미널 초안");
  const original = { instruction: "r", text: "예약", original: "예약" };
  const first = { ...original, text: "첫 번째\u202e글", images: ["one"] };
  const second = { ...original, text: "다른 창의 글", images: ["one"] };
  if (state === "running") expect(reserveMove(id, { owner: "move", text: original.text })).toBe(true);
  await storeEdit(id, original);
  await storeEdit(id, first, original);
  await storeEdit(id, second, original);
  returning(id, "other", "전달을 확인할 글");
  // The daemon committed the move, but no window received the move notice.
  forgetWindow();
  await useDrafts.persist.rehydrate();
  const writeText = vi.fn().mockRejectedValueOnce(new Error("busy")).mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  const { wire } = await renderAgents(state === "closed" ? [] : [moved], { gets: [moved] });
  await act(async () => void openTarget({ kind: "agent", id }));
  await screen.findByRole("article", { name: "에이전트 작업 상세" });
  const summary = screen.getByText(left);
  fireEvent.click(summary);
  const panel = within(summary.closest("details")!);
  expect(panel.getByText("첫 번째\\u{202e}글")).toBeVisible();
  expect(panel.getByText(second.text)).toBeVisible();
  expect(panel.getByText("전달을 확인할 글")).toBeVisible();
  expect(panel.getByText(/그림 1개/)).toBeVisible();
  expect(panel.getByText(/보이지 않는 문자/)).toBeVisible();
  expect(panel.queryByRole("button", { name: /넣기|보내기/ })).toBeNull();
  expect(writeText).not.toHaveBeenCalled();
  const copy = panel.getByRole("button", { name: "1번 글 복사" });
  fireEvent.click(copy);
  expect(await panel.findByRole("alert")).toHaveTextContent("복사하지 못했습니다");
  fireEvent.click(copy);
  await waitFor(() => expect(panel.queryByRole("alert")).toBeNull());
  expect(writeText).toHaveBeenLastCalledWith(first.text);
  fireEvent.click(panel.getByRole("button", { name: "2번 글 복사" }));
  await waitFor(() => expect(writeText).toHaveBeenLastCalledWith(second.text));
  expect(editStored(id, first)).toBe(true);
  expect(editStored(id, second)).toBe(true);
  expect(returns(id)).toMatchObject([{ text: "전달을 확인할 글" }]);
  expect(draftOf(id).text).toBe("터미널 초안");
  expect(wire.requests("agents.send")).toHaveLength(0);
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(wire.requests("agents.queue")).toHaveLength(0);
});

test("a moved task follows new edits and returns even with no original reservation backup", async () => {
  const id = "late";
  const moved = { ...task(id), wasChat: true };
  const { wire } = await renderAgents([moved]);
  await act(async () => void openTarget({ kind: "agent", id }));
  await screen.findByRole("article", { name: "에이전트 작업 상세" });
  expect(screen.queryByText(left)).toBeNull();
  const key = "devbox.agentDrafts";
  const oldValue = localStorage.getItem(key);
  await storeEdit(id, { instruction: "r", original: "예약", text: "다른 창에서 고친 글" });
  const newValue = localStorage.getItem(key);
  act(() => void window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue })));
  fireEvent.click(screen.getByText(left));
  expect(screen.getByText("다른 창에서 고친 글")).toBeVisible();
  act(() => void returning(id, "r2", "나중에 돌아온 글"));
  expect(screen.getByText("나중에 돌아온 글")).toBeVisible();
  expect(draftOf(id).text).toBe("");
  expect(wire.requests("agents.send")).toHaveLength(0);
});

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
