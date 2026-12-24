import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ComponentProps } from "react";
import type { ChatConversation, QueuedInstruction, SubmitInstruction, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { Composer } from "./Composer";
import { feedOf } from "./feed";
import { forgetWindow } from "./submission";

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, revisions: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
});
afterEach(cleanup);

type Props = Partial<ComponentProps<typeof Composer>> & {
  state?: Partial<ChatConversation>;
  items?: TimelineItem[];
};
const turn = { id: "t1", by: "user" as const, startedMs: 1 };
const row = (id: string, over: Partial<QueuedInstruction> = {}): QueuedInstruction => ({
  id,
  content: { type: "text", text: "보낼 글" },
  state: "sending",
  reason: null,
  version: 1,
  atMs: 1,
  ...over,
});

async function mount(first: Props = {}, wire = new ProjectWire()) {
  const feed = (props: Props) => feedOf(wire.client, props.task?.id ?? "c");
  const put = (props: Props) => act(() => feed(props).accept(conversation(props.task?.id ?? "c", props.state)));
  const node = ({ state, items, ...props }: Props) => (
    <RpcProvider client={wire.client}>
      <Composer task={chatTask(props.task?.id ?? "c")} feed={feed(props)} {...props} />
    </RpcProvider>
  );
  put(first);
  const view = render(node(first));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const box = () => screen.getByLabelText("에이전트에게 보낼 지시");
  const type = (value: string) => fireEvent.change(box(), { target: { value } });
  const press = () => {
    fireEvent.keyDown(box(), { key: "Enter", ctrlKey: true });
    fireEvent.keyUp(box(), { key: "Enter", ctrlKey: true });
  };
  const sent = (count: number) => waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(count));
  const params = (index = -1) => wire.request("agents.submit", index).params as SubmitInstruction;
  const answer = (over: Partial<QueuedInstruction> = {}) =>
    act(async () => wire.reply("agents.submit", row(params().requestId, over)));
  const refuse = (code: string, method = "agents.submit") =>
    act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code } }));
  /** The connection breaks before the answer, and comes back. */
  const lose = async () => {
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await waitFor(() => expect(wire.client.state).toBe("ready"));
  };
  return {
    wire,
    view,
    box,
    type,
    press,
    sent,
    params,
    answer,
    refuse,
    lose,
    show: (props: Props) => {
      put(props);
      view.rerender(node(props));
    },
    /** The rows of the conversation are read. */
    async read(items: TimelineItem[]) {
      act(() => void feed({}).retain());
      await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
      await act(async () => wire.reply("agents.timeline", { items, change: 1, more: false }));
    },
  };
}
const button = (name: RegExp) => screen.getByRole("button", { name });

test("the button says what a press does", async () => {
  const chat = await mount();
  chat.type("글");
  expect(button(/^보내기/)).toBeEnabled();
  for (const state of [{ turn }, { requests: [1] }, { sending: 1 }, { compacting: 1 }]) {
    chat.show({ state });
    expect(button(/^전송 예약/)).toBeEnabled();
  }
  chat.show({ state: { turn } });
  chat.press();
  await chat.sent(1);
  expect(chat.params()).toEqual({
    id: "c",
    requestId: expect.any(String),
    generation: 1,
    content: { type: "text", text: "글" },
    how: { type: "queue" },
  });
});

test.each<[string, Props]>([
  ["a failed task", { task: chatTask("c", "failed") }],
  ["a conversation this version cannot steer", { state: { process: "unknown" } }],
  ["an opening conversation", { state: { process: "starting" } }],
])("%s sends nothing and keeps the box writable", async (_name, props) => {
  const chat = await mount(props);
  chat.type("글");
  expect(chat.box()).toBeEnabled();
  expect(button(/^보내기/)).toBeDisabled();
  chat.press();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});

test("a tool that was turned off is opened by the instruction", async () => {
  const chat = await mount({ state: { process: "off" } });
  chat.type("글");
  chat.press();
  await chat.sent(1);
  expect(chat.params().how).toEqual({ type: "send" });
  await chat.answer();
  await waitFor(() => expect(chat.box()).toHaveValue(""));
});

test("an_answer_lost_is_asked_again_with_the_same_number", async () => {
  const chat = await mount();
  chat.type("계속");
  chat.press();
  await chat.sent(1);
  const first = chat.params();
  await chat.lose();
  expect(chat.box()).toHaveValue("계속");
  expect(screen.getByRole("alert")).toHaveTextContent("확인하지 못했습니다");
  // Nothing goes again by itself.
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  chat.show({ state: { turn } });
  expect(button(/^전송 예약/)).toBeEnabled();
  chat.press();
  await chat.sent(2);
  expect(chat.params()).toEqual(first);
  await chat.lose();

  // Also in a window that is drawn anew.
  chat.view.unmount();
  forgetWindow();
  const again = await mount({ state: { turn } });
  expect(again.box()).toHaveValue("계속");
  again.press();
  await again.sent(1);
  expect(again.params()).toMatchObject({ requestId: first.requestId, how: { type: "send" } });
  await again.lose();

  again.type("계속해");
  again.press();
  await again.sent(2);
  expect(again.params().requestId).not.toBe(first.requestId);
  expect(again.params().how).toEqual({ type: "queue" });
});

test("a_refused_send_keeps_the_text", async () => {
  const chat = await mount();
  chat.type("보낼 글");
  chat.press();
  await chat.sent(1);
  const first = chat.params().requestId;
  chat.show({ state: { turn } });
  await chat.refuse("agents.turn_running");
  expect(chat.box()).toHaveValue("보낼 글");
  expect(screen.getByRole("alert")).toHaveTextContent(
    "답변 중이라 보내지 않았습니다 [전송 예약]을 누르거나 답변이 끝난 뒤 보내세요.",
  );
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  fireEvent.click(button(/^전송 예약/));
  await chat.sent(2);
  expect(chat.params()).toMatchObject({ how: { type: "queue" } });
  // The refusal was an answer: that number is done with.
  expect(chat.params().requestId).not.toBe(first);
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test("an_edit_after_sending_survives", async () => {
  const chat = await mount();
  chat.type("보낸 글");
  chat.press();
  chat.press();
  await chat.sent(1);
  expect(button(/^보내기/)).toBeDisabled();
  chat.type("고친 글");
  await chat.answer();
  expect(chat.box()).toHaveValue("고친 글");
});

test("another_task_never_gets_the_text", async () => {
  const chat = await mount();
  chat.type("c의 글");
  chat.press();
  await chat.sent(1);
  chat.show({ task: chatTask("d") });
  chat.type("d의 글");
  expect(button(/^보내기/)).toBeEnabled();
  await chat.refuse("agents.chat_off");
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(chat.box()).toHaveValue("d의 글");
  expect(useDrafts.getState().text.c).toBe("c의 글");
});

test("an_answer_while_the_tab_is_hidden_still_clears_the_text", async () => {
  const chat = await mount();
  chat.type("보낼 글");
  chat.press();
  await chat.sent(1);
  chat.view.rerender(<RpcProvider client={chat.wire.client}>{null}</RpcProvider>);
  await chat.answer();
  chat.show({});
  expect(chat.box()).toHaveValue("");
});

test("a text on its way is not offered again after a look at another tab", async () => {
  const chat = await mount();
  chat.type("보낼 글");
  chat.press();
  await chat.sent(1);
  chat.view.rerender(<RpcProvider client={chat.wire.client}>{null}</RpcProvider>);
  chat.show({});
  expect(button(/^보내기/)).toBeDisabled();
  chat.press();
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  await chat.answer();
  expect(chat.box()).toHaveValue("");
});

test("ctrl_enter_during_a_composition_sends_once_after_it", async () => {
  const chat = await mount();
  chat.type("지시 ㄱ");
  fireEvent.compositionStart(chat.box());
  fireEvent.keyDown(chat.box(), { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.keyDown(chat.box(), { key: "Enter", ctrlKey: true, repeat: true, isComposing: true });
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  fireEvent.compositionEnd(chat.box(), { target: { value: "지시 가" }, data: "가" });
  await chat.sent(1);
  await act(async () => {});
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  expect(chat.params().content).toEqual({ type: "text", text: "지시 가" });
});

test("esc_does_not_interrupt", async () => {
  const chat = await mount({ state: { turn } });
  fireEvent.keyDown(chat.box(), { key: "Escape" });
  fireEvent.keyDown(button(/^중단$/), { key: "Escape" });
  await act(async () => {});
  expect(chat.wire.requests("agents.interrupt")).toHaveLength(0);
});

test("a_stop_names_the_turn_on_screen", async () => {
  const chat = await mount({ state: { turn } });
  chat.type("남길 글");
  fireEvent.click(button(/^중단$/));
  await waitFor(() => expect(chat.wire.requests("agents.interrupt")).toHaveLength(1));
  expect(chat.wire.request("agents.interrupt").params).toEqual({
    id: "c",
    generation: 1,
    what: { type: "turn", turn: "t1" },
  });
  expect(button(/^중단하는 중…$/)).toBeDisabled();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  await act(async () => chat.wire.reply("agents.interrupt", {}));
  chat.show({ state: { turn, stopping: 1, interrupting: true } });
  expect(button(/^중단하는 중…$/)).toBeDisabled();
  // Only an answer asked for the stop: the tool may go on, so it can be pressed.
  chat.show({ state: { turn, stopping: 1 } });
  expect(button(/^중단$/)).toBeEnabled();
  chat.show({});
  expect(screen.queryByRole("button", { name: /중단/ })).not.toBeInTheDocument();
});

test("a stop that comes too late only says that the answer had ended", async () => {
  const chat = await mount({ state: { turn } });
  fireEvent.click(button(/^중단$/));
  await waitFor(() => expect(chat.wire.requests("agents.interrupt")).toHaveLength(1));
  chat.show({});
  await chat.refuse("agents.turn_over", "agents.interrupt");
  expect(screen.getByRole("alert").textContent).toBe("답변이 이미 끝났습니다");
  // Not said over a later answer.
  chat.show({ state: { turn: { ...turn, id: "t2" } } });
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test("a_number_the_daemon_knows_is_not_used_again", async () => {
  const sentRow = (instruction: string): TimelineItem => ({
    position: 1,
    atMs: 1,
    turn: null,
    open: false,
    body: { kind: "user", text: "계속", instruction },
    part: 0,
    shown: null,
  });
  for (const told of ["queue", "row"] as const) {
    const chat = await mount();
    chat.type("계속");
    chat.press();
    await chat.sent(1);
    const first = chat.params().requestId;
    await chat.lose();
    if (told === "queue") chat.show({ state: { queue: { paused: null, direct: null, items: [row(first)] } } });
    else await chat.read([sentRow(first)]);
    await waitFor(() => expect(chat.box()).toHaveValue(""));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    chat.show({});
    chat.type("계속");
    chat.press();
    await chat.sent(2);
    expect(chat.params().requestId).not.toBe(first);
    await chat.answer();
    chat.view.unmount();
  }
});

test("a_withdrawn_instruction_is_not_taken_for_sent", async () => {
  const chat = await mount();
  chat.type("되돌렸던 글");
  chat.press();
  await chat.sent(1);
  const first = chat.params().requestId;
  await chat.answer({ state: "withdrawn" });
  expect(chat.box()).toHaveValue("되돌렸던 글");
  expect(screen.getByRole("alert")).toHaveTextContent(
    "앞서 되돌린 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다.",
  );
  chat.press();
  await chat.sent(2);
  expect(chat.params().requestId).not.toBe(first);
});

test("another_windows_success_keeps_this_number", async () => {
  const mine = await mount();
  mine.type("글");
  mine.press();
  await mine.sent(1);
  const first = mine.params().requestId;
  await mine.lose();
  // The other window shares the storage and sends something of its own.
  const other = await mount({ task: chatTask("c") });
  const [, otherBox] = screen.getAllByLabelText("에이전트에게 보낼 지시");
  fireEvent.change(otherBox!, { target: { value: "다른 글" } });
  fireEvent.submit(otherBox!.closest("form")!);
  await other.sent(1);
  await other.answer();
  other.view.unmount();
  // Only the storage is left to say what was kept.
  forgetWindow();
  mine.type("글");
  mine.press();
  await mine.sent(2);
  expect(mine.params().requestId).toBe(first);
});

test("an answer lost after the instruction was seen to arrive says nothing", async () => {
  const chat = await mount();
  chat.type("글");
  chat.press();
  await chat.sent(1);
  chat.show({ state: { queue: { paused: null, direct: null, items: [row(chat.params().requestId)] } } });
  await waitFor(() => expect(chat.box()).toHaveValue(""));
  await chat.lose();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

const untrusted = {
  code: "agents.folder_trust",
  detail: { folder: "/fixture/worktree", files: [".mcp.json"], more: 0, digest: "d", without: true, note: null },
};

test("a stopped conversation asks about the folder and sends the same instruction again", async () => {
  const chat = await mount({ state: { process: "off" } });
  const ask = () =>
    act(async () =>
      chat.wire.deliver({ type: "response", id: chat.wire.request("agents.submit", -1).id, error: untrusted }),
    );
  chat.type("글");
  chat.press();
  await chat.sent(1);
  await ask();
  expect(screen.getByText("이 작업의 작업 폴더: /fixture/worktree")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "설정 없이 보내기" }));
  await chat.sent(2);
  expect(chat.params()).toEqual({ ...chat.params(0), trust: { digest: "d", answer: "without" } });
  await chat.answer();
  await waitFor(() => expect(chat.box()).toHaveValue(""));
});

test("a cancelled folder question keeps the text and sends nothing more", async () => {
  const chat = await mount({ state: { process: "off" } });
  chat.type("글");
  chat.press();
  await chat.sent(1);
  const first = chat.params().requestId;
  await act(async () =>
    chat.wire.deliver({ type: "response", id: chat.wire.request("agents.submit", -1).id, error: untrusted }),
  );
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "취소" })));
  expect(chat.box()).toHaveValue("글");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  await waitFor(() => expect(button(/^보내기/)).toBeEnabled());
  chat.press();
  await chat.sent(2);
  expect(chat.params().requestId).toBe(first);
});
