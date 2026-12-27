import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { watchInput } from "../../../workbench/input";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { forgetShellPlaces } from "../../terminal/shown";
import { write } from "../../terminal/shownPlaces";
import { answerRows, sizedList, timelinePage } from "../chat/testing";
import { chatTask, conversation, task } from "../test-fixtures";
import { renderAgents } from "../test-panes";
import { useAgentsUi } from "../ui";

const { chat, terminal } = vi.hoisted(() => {
  function pending() {
    let release!: () => void;
    const ready = new Promise<void>((resolve) => {
      release = resolve;
    });
    return { ready, release };
  }
  return { chat: pending(), terminal: pending() };
});
vi.mock("../../folders/FolderView", () => ({
  FolderView: ({ onQuote }: { onQuote(): void }) => (
    <button type="button" onClick={onQuote}>
      지시에 인용
    </button>
  ),
}));
vi.mock("../chat/ChatTab", async (original) => {
  await chat.ready;
  return original<typeof import("../chat/ChatTab")>();
});
// Mirror the terminal's delayed mount and its focus permission, without a PTY.
vi.mock("../../terminal/TerminalView", async () => {
  await terminal.ready;
  const { useEffect, useRef } = await import("react");
  return {
    TerminalView({ focusRequest, mayFocus }: { focusRequest?: number; mayFocus?(): boolean }) {
      const input = useRef<HTMLInputElement>(null);
      useEffect(() => {
        if (focusRequest !== undefined && (mayFocus?.() ?? true)) input.current?.focus();
      }, [focusRequest, mayFocus]);
      return <input ref={input} aria-label="터미널 입력" />;
    },
  };
});

beforeEach(() => {
  resetWorkbench();
  sizedList({ width: 800, height: 400, row: 40 });
  return watchInput(window);
});
afterEach(() => {
  cleanup();
  forgetShellPlaces();
});

async function open(each: ReturnType<typeof task>) {
  useAgentsUi.setState({ detailTabs: { [each.id]: "files" } });
  const { wire } = await renderAgents([each], { around: <input aria-label="다른 칸" /> });
  Object.assign(wire.handlers, {
    "agents.timeline": () => timelinePage(answerRows(1, 60), 1),
    "agents.conversation": () => conversation(each.id),
  });
  await act(async () => void openTarget({ kind: "agent", id: each.id }));
  await screen.findByRole("button", { name: "지시에 인용" });
  return screen.getByLabelText("다른 칸");
}

test("the real chat editor does not steal input after its first import and a new quote can focus it", async () => {
  const other = await open(chatTask("chat"));
  const quote = () => userEvent.click(screen.getByRole("button", { name: "지시에 인용" }));
  await quote();
  expect(screen.getByText("대화 화면을 여는 중…")).toBeInTheDocument();
  await userEvent.type(other, "here");
  await act(async () => {
    chat.release();
    await vi.dynamicImportSettled();
  });
  const editor = await screen.findByRole("textbox", { name: "에이전트에게 보낼 지시" });
  expect(editor).not.toHaveFocus();
  expect(other).toHaveFocus();
  await userEvent.click(screen.getByRole("tab", { name: "파일" }));
  await quote();
  await waitFor(() => expect(screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" })).toHaveFocus());
});

test("an explicit terminal request expires with intervening input but the next request still owns its place", async () => {
  const other = await open(task("shell", "waiting"));
  const show = async () => userEvent.click(await screen.findByRole("button", { name: "터미널에서 응답" }));
  await show();
  expect(screen.getByText("터미널 화면을 여는 중…")).toBeInTheDocument();
  other.focus();
  fireEvent.compositionStart(other);
  await act(async () => {
    terminal.release();
    await vi.dynamicImportSettled();
  });
  const input = await screen.findByLabelText("터미널 입력");
  expect(other).toHaveFocus();
  fireEvent.compositionEnd(other);
  // Taking this pane updates the shell selection counter itself.
  write("elsewhere", []);
  await show();
  expect(input).toHaveFocus();
});
