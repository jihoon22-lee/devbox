import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ChatConversation, ChatWork } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";
import { openedOf } from "./opened";
import { sizedList } from "./testing";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  openedOf("c").clear();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const turn = { id: "t", by: "user" as const, startedMs: 1 };
const work = (id: string, command = `npm run ${id}`): ChatWork => ({ id, command, process: true });

async function mount(first: Partial<ChatConversation>) {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "c");
  const put = (state: Partial<ChatConversation>) => act(async () => feed.accept(conversation("c", state)));
  await put(first);
  const tree = (shown: boolean) => (
    <RpcProvider client={wire.client}>{shown && <ChatTab task={chatTask("c")} />}</RpcProvider>
  );
  const view = render(tree(true));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return { wire, put, look: (shown: boolean) => view.rerender(tree(shown)) };
}
const line = () => screen.queryByRole("button", { name: /^도구가 띄운 작업/ });
const isOpen = () => line()!.getAttribute("aria-expanded") === "true";
const end = () => screen.queryByRole("button", { name: "끝내기" });
const STUCK = "도구가 이 작업을 끝내지 않았습니다. [세션 끝내기]를 누르면 함께 끝낼 수 있습니다.";

test("without work of the tool there is nothing", async () => {
  const { put } = await mount({ work: null });
  expect(line()).not.toBeInTheDocument();
  await put({ work: [] });
  expect(line()).not.toBeInTheDocument();
});

test("it is folded during a turn and open after it", async () => {
  const { put } = await mount({ turn, work: [work("dev", "bash -lc 'npm run dev\nnpm test'"), work("b")] });
  expect(line()).toHaveTextContent("도구가 띄운 작업 2개");
  expect(isOpen()).toBe(false);
  await put({ work: [work("dev", "bash -lc 'npm run dev\nnpm test'"), work("b")] });
  expect(isOpen()).toBe(true);
  expect(screen.getByText("npm run dev …")).toHaveAttribute("title", "bash -lc 'npm run dev\nnpm test'");
  expect(screen.getAllByRole("button", { name: "끝내기" })).toHaveLength(2);
});

test("what the user pressed holds until nothing runs", async () => {
  const { put } = await mount({ work: [work("a")] });
  fireEvent.click(line()!);
  expect(isOpen()).toBe(false);
  await put({ turn, work: [work("a")] });
  await put({ work: [work("a"), work("b")] });
  expect(isOpen()).toBe(false);
  await put({ work: [] });
  await put({ work: [work("c")] });
  expect(isOpen()).toBe(true);
});

test("[끝내기] asks once and waits until the work is gone", async () => {
  const { wire, put, look } = await mount({ generation: 3, work: [work("a")] });
  const button = end()!;
  button.focus();
  fireEvent.click(button);
  fireEvent.click(button);
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  expect(wire.request("agents.interrupt").params).toEqual({
    id: "c",
    generation: 3,
    what: { type: "work", work: "a" },
  });
  await act(async () => wire.reply("agents.interrupt", {}));
  const waiting = () => screen.getByRole("button", { name: "끝내는 중…" });
  fireEvent.click(waiting());
  // Nor after a fold or a look at another tab.
  fireEvent.click(line()!);
  fireEvent.click(line()!);
  look(false);
  look(true);
  fireEvent.click(waiting());
  expect(wire.requests("agents.interrupt")).toHaveLength(1);
  waiting().focus();
  await put({ generation: 3, work: [] });
  expect(line()).not.toBeInTheDocument();
  expect(screen.getByLabelText("에이전트에게 보낼 지시")).toHaveFocus();
});

test("when one of several has ended, its focus goes to the line above them", async () => {
  const { put } = await mount({ work: [work("a"), work("b")] });
  screen.getAllByRole("button", { name: "끝내기" })[0]!.focus();
  await put({ work: [work("b")] });
  expect(line()).toHaveFocus();
  end()!.focus();
  await put({ work: [work("b"), work("c")] });
  expect(screen.getAllByRole("button", { name: "끝내기" })[0]).toHaveFocus();
});

test("the focus stays where the user has it when the work ends", async () => {
  const { put } = await mount({ work: [work("a")] });
  const log = screen.getByRole("log");
  log.focus();
  await put({ work: null });
  expect(log).toHaveFocus();
});

test("a tool that does not end it is said to after 10 seconds", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const { wire } = await mount({ work: [work("a")] });
  fireEvent.click(end()!);
  await act(async () => void vi.advanceTimersByTime(9000));
  expect(end()).not.toBeInTheDocument();
  expect(screen.queryByText(STUCK)).not.toBeInTheDocument();
  await act(async () => void vi.advanceTimersByTime(2000));
  expect(screen.getByText(STUCK)).toBeInTheDocument();
  fireEvent.click(end()!);
  expect(screen.queryByText(STUCK)).not.toBeInTheDocument();
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(2));
});

test("a refusal is said and can be tried again", async () => {
  const { wire } = await mount({ work: [work("a")] });
  fireEvent.click(end()!);
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  await act(async () => wire.fail("agents.interrupt"));
  expect(screen.getByRole("alert")).not.toBeEmptyDOMElement();
  expect(end()).toBeInTheDocument();
});

test("only a supported ACP child has an individual cancel action", async () => {
  const { wire } = await mount({
    generation: 2,
    work: [
      { ...work("a"), subagent: true, canCancel: false },
      { ...work("b"), subagent: true, canCancel: true },
    ],
  });
  expect(screen.getByText("개별 중단 미지원")).toBeInTheDocument();
  const cancel = screen.getByRole("button", { name: "하위 작업 중단" });
  fireEvent.click(cancel);
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  expect(wire.request("agents.interrupt").params).toEqual({
    id: "c",
    generation: 2,
    what: { type: "work", work: "b" },
  });
});
