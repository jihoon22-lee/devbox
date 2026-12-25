import { act, cleanup, createEvent, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRpcQuery } from "../../../rpc/query";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { openNewTerminal } from "../../terminal/newTerminal";
import { useDrafts } from "../detail/drafts";
import { chatTask, profiles } from "../test-fixtures";
import { SuggestLine } from "./SuggestLine";
import type { SuggestNow } from "./suggest";
import { mount as mountComposer, names } from "./test-composer";
import { chatEditor, typeText } from "./testing";

vi.mock("../../terminal/newTerminal", async (original) => ({
  ...(await original<typeof import("../../terminal/newTerminal")>()),
  openNewTerminal: vi.fn(async () => true),
}));

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  vi.mocked(openNewTerminal).mockClear();
});
afterEach(cleanup);

const task = { ...chatTask("a"), workdir: "/work/내 폴더" };
const TERMINAL = "로그인처럼 터미널 화면이 필요한 명령은 여기에 없습니다.";
const button = () => screen.queryByRole("button", { name: "터미널에서 열기" });
/** Is there with the answer, also where the line shows nothing of it. */
function Told() {
  return useRpcQuery("agents.profiles", {}).data ? <i data-testid="told" /> : null;
}

async function mount(note?: string, { popout = false, items = profiles } = {}) {
  const wire = new ProjectWire();
  const now: SuggestNow = { source: "command", query: "", found: { items: [], note } };
  render(
    <RpcProvider client={wire.client}>
      <SuggestLine now={now} task={task} tool="claude" popout={popout} />
      <Told />
    </RpcProvider>,
  );
  await act(async () => {});
  await act(async () => wire.reply("agents.profiles", { items }));
  await screen.findByTestId("told");
}

test.each([
  "도구가 아직 명령 목록을 알려 주지 않았습니다.",
  "이 도구가 알려 준 명령이 없습니다.",
  "맞는 명령이 없습니다.",
])("%s", async (note) => {
  await mount(note);
  expect(screen.getByRole("status")).toHaveTextContent(new RegExp(`^${note}$`));
  expect(screen.getByText(TERMINAL, { exact: false })).toBeInTheDocument();
});

test("with candidates only the way to a terminal is there", async () => {
  await mount();
  expect(screen.getByRole("status")).toBeEmptyDOMElement();
  expect(screen.getByText(TERMINAL, { exact: false })).toBeInTheDocument();
});

test("the tool opens in a terminal in the task's folder", async () => {
  await mount();
  fireEvent.click(button()!);
  expect(vi.mocked(openNewTerminal).mock.calls).toEqual([
    [{ at: { folder: "/work/내 폴더" }, command: "claude", label: "Claude Code" }],
  ]);
});

test("a window of its own and a profile that is gone have no button", async () => {
  await mount(undefined, { popout: true });
  expect(button()).not.toBeInTheDocument();
  cleanup();
  await mount(undefined, { items: profiles.filter(({ id }) => id !== "claude") });
  expect(button()).not.toBeInTheDocument();
  expect(screen.getByText(TERMINAL, { exact: false })).toBeInTheDocument();
});

test("a press of the mouse leaves the focus in the box, and a held Enter opens one terminal", async () => {
  await mount();
  const down = createEvent.mouseDown(button()!);
  fireEvent(button()!, down);
  expect(down.defaultPrevented).toBe(true);
  // The browser clicks once more for each repeat that is not prevented.
  const [first, held] = [false, true].map((repeat) => createEvent.keyDown(button()!, { key: "Enter", repeat }));
  fireEvent(button()!, first!);
  fireEvent(button()!, held!);
  expect([first!.defaultPrevented, held!.defaultPrevented]).toEqual([false, true]);
  // A held Tab goes on to the next one.
  expect(fireEvent.keyDown(button()!, { key: "Tab", repeat: true })).toBe(true);
});

test("Esc, Tab and Enter lead to it from the box", async () => {
  const chat = await mountComposer({ task, state: names("review") });
  const user = userEvent.setup();
  act(() => chatEditor().focus());
  typeText("/");
  expect(await screen.findByRole("option")).toHaveTextContent("/review");
  await waitFor(() => expect(chat.wire.requests("agents.profiles")).toHaveLength(1));
  await act(async () => chat.wire.reply("agents.profiles", { items: profiles }));
  await waitFor(() => expect(button()).toBeInTheDocument());
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("option")).not.toBeInTheDocument();
  await user.keyboard("{Tab}");
  expect(button()).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(openNewTerminal).toHaveBeenCalledTimes(1);
  expect(chat.text()).toBe("/");
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  // Out of the box, the line goes away.
  act(() => button()!.blur());
  expect(button()).not.toBeInTheDocument();
});

test("a search of files says that it takes long, and then only what came of it", () => {
  vi.useFakeTimers();
  const wire = new ProjectWire();
  const node = (now: SuggestNow) => (
    <RpcProvider client={wire.client}>
      <SuggestLine now={now} task={task} tool="합성 도구" />
    </RpcProvider>
  );
  const view = render(node({ source: "path", query: "" }));
  const status = () => screen.getByRole("status").textContent;
  const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));
  pass(299);
  expect(status()).toBe("");
  // The next letter is part of the same wait.
  view.rerender(node({ source: "path", query: "m" }));
  pass(1);
  expect(status()).toBe("파일을 찾는 중…");
  view.rerender(node({ source: "path", query: "me" }));
  expect(status()).toBe("파일을 찾는 중…");
  view.rerender(node({ source: "path", query: "me", found: { items: [], note: "맞는 파일이 없습니다." } }));
  expect(view.container.textContent).toBe("맞는 파일이 없습니다.");
  view.rerender(node({ source: "path", query: "mem" }));
  expect(status()).toBe("");
  expect(screen.queryByRole("button")).toBeNull();
  expect(wire.requests("agents.profiles")).toHaveLength(0);
  vi.useRealTimers();
});
