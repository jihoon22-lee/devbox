import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import type { ChatConversation, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { draftOf, useDrafts, useSending } from "../detail/drafts";
import { chatTask } from "../test-fixtures";
import { useParts } from "./parts/parts";
import { forgetWindow, intoDraft, returns } from "./submission";
import { button, commandLine, mount, names, type Props, row, turn } from "./test-composer";
import { fakeClock } from "./test-layout";
import { boxText, chatEditor, composeText, pasteText, pressKey, typeText } from "./testing";

beforeEach(() => {
  localStorage.clear();
  useParts.setState({ parts: {} });
  useDrafts.setState({ text: {}, revisions: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
});
afterEach(cleanup);

test("the button says what a press does", async () => {
  const chat = await mount();
  chat.type("글");
  expect(button(/^보내기/)).toBeEnabled();
  for (const state of [
    { turn },
    { requests: [1] },
    { sending: 1 },
    { compacting: 1 },
    { process: "starting" as const },
  ]) {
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
  await waitFor(() => expect(boxText()).toBe(""));
});

test("an_answer_lost_is_asked_again_with_the_same_number", async () => {
  const chat = await mount();
  chat.type("계속");
  chat.press();
  await chat.sent(1);
  const first = chat.params();
  await chat.lose();
  expect(boxText()).toBe("계속");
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
  expect(boxText()).toBe("계속");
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
  expect(boxText()).toBe("보낼 글");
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
  expect(button(/^보내는 중…$/)).toBeDisabled();
  chat.type("고친 글");
  await chat.answer();
  expect(boxText()).toBe("고친 글");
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
  expect(boxText()).toBe("d의 글");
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
  expect(boxText()).toBe("");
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
  expect(boxText()).toBe("");
});

test("ctrl_enter_during_a_composition_sends_once_after_it", async () => {
  const chat = await mount();
  chat.type("지시 ㄱ");
  fireEvent.compositionStart(chat.box());
  fireEvent.keyDown(chat.box(), { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.keyDown(chat.box(), { key: "Enter", ctrlKey: true, repeat: true, isComposing: true });
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  // The last letter comes in after the event.
  fireEvent.compositionEnd(chat.box());
  composeText("가", 1);
  await chat.sent(1);
  await act(async () => {});
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  expect(chat.params().content).toEqual({ type: "text", text: "지시 가" });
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
    await waitFor(() => expect(boxText()).toBe(""));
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
  expect(boxText()).toBe("되돌렸던 글");
  expect(screen.getByRole("alert")).toHaveTextContent(
    "앞서 되돌린 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다.",
  );
  chat.press();
  await chat.sent(2);
  expect(chat.params().requestId).not.toBe(first);
});

const SENT_BEFORE = "이미 보낸 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다.";

test("a repeat of the press whose answer was lost empties the box once the instruction is there", async () => {
  const chat = await mount();
  chat.type("계속");
  chat.press();
  await chat.sent(1);
  const first = chat.params().requestId;
  await chat.lose();
  chat.press();
  await chat.sent(2);
  expect(chat.params().requestId).toBe(first);
  await chat.answer({ state: "accepted" });
  expect(boxText()).toBe("");
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test.each(["the same window", "a window opened anew"])(
  "an_instruction_that_was_sent_long_ago_is_not_taken_for_sent_now, in %s",
  async (where) => {
    let chat = await mount();
    chat.type("계속");
    chat.press();
    await chat.sent(1);
    const first = chat.params().requestId;
    await chat.lose();
    if (where === "a window opened anew") {
      chat.view.unmount();
      forgetWindow();
      chat = await mount();
    }
    // Make a new revision in either window. Reopening the same revision
    // alone now proves it was this press, even without the in-memory copy.
    chat.type("다른 일");
    chat.type("계속");
    chat.press();
    await chat.sent(where === "the same window" ? 2 : 1);
    expect(chat.params().requestId).toBe(first);
    await chat.answer({ state: "accepted" });
    expect(boxText()).toBe("계속");
    expect(screen.getByRole("alert")).toHaveTextContent(SENT_BEFORE);
    chat.press();
    await chat.sent(where === "the same window" ? 3 : 2);
    expect(chat.params().requestId).not.toBe(first);
    await chat.answer();
    expect(boxText()).toBe("");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  },
);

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
  act(() => otherBox!.focus());
  other.type("다른 글");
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
  // The draft waits for the send to end.
  expect(boxText()).toBe("글");
  await chat.lose();
  await waitFor(() => expect(boxText()).toBe(""));
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

const untrusted = {
  code: "agents.folder_trust",
  detail: { folder: "/fixture/worktree", files: [".mcp.json"], more: 0, digest: "d", without: true, note: null },
};

test("a stopped conversation asks about the folder and sends the same instruction again", async () => {
  const { later } = fakeClock();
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
  await later();
  fireEvent.click(screen.getByRole("button", { name: "설정 없이 보내기" }));
  await chat.sent(2);
  expect(chat.params()).toEqual({ ...chat.params(0), trust: { digest: "d", answer: "without" } });
  await chat.answer();
  await waitFor(() => expect(boxText()).toBe(""));
});

test("a cancelled folder question keeps the text also when another one was written before it came", async () => {
  const chat = await mount({ state: { process: "off" } });
  chat.type("글");
  chat.press();
  await chat.sent(1);
  chat.type("그 다음");
  await act(async () =>
    chat.wire.deliver({ type: "response", id: chat.wire.request("agents.submit", -1).id, error: untrusted }),
  );
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "취소" })));
  expect(boxText()).toBe("그 다음\n\n글");
  expect(returns("c")).toEqual([]);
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
  expect(boxText()).toBe("글");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  await waitFor(() => expect(button(/^보내기/)).toBeEnabled());
  chat.press();
  await chat.sent(2);
  expect(chat.params().requestId).toBe(first);
});

test("a_composition_that_ends_after_leaving_goes_nowhere", async () => {
  const chat = await mount();
  useDrafts.getState().set("d", "d의 글");
  typeText("c의 글");
  const left = chat.box();
  fireEvent.compositionStart(left);
  composeText("ㅎ");
  composeText("하", 1);
  fireEvent.keyDown(left, { key: "Enter", ctrlKey: true, isComposing: true });
  chat.show({ task: chatTask("d") });
  fireEvent.compositionEnd(left);
  fireEvent.keyUp(left, { key: "Enter", ctrlKey: true });
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(boxText()).toBe("d의 글");
  expect(useDrafts.getState().text).toEqual({ c: "c의 글하", d: "d의 글" });
});

test("a send that waited for a composition is dropped when the task changes right behind it", async () => {
  const chat = await mount();
  typeText("c의 글");
  const left = chat.box();
  fireEvent.compositionStart(left);
  composeText("하");
  fireEvent.keyDown(left, { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.compositionEnd(left);
  chat.show({ task: chatTask("d") });
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(useDrafts.getState().text.c).toBe("c의 글하");
});

test("a_command_takes_no_image", async () => {
  const image = { id: "one", name: "one.png", size: 8, mime: "image/png" };
  useParts.getState().change("c", (now) => ({ ...now, images: [image] }));
  const chat = await mount({ state: { ...names("x") } });
  typeText("/x a");
  chat.press();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(
    screen.getByText("명령에는 그림과 인용을 함께 보낼 수 없습니다. 빼거나 명령 표시를 떼세요."),
  ).toBeInTheDocument();
  fireEvent.click(button(/^글로 바꾸기/));
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "/x a", images: ["one"] });
});

test("a_marked_word_goes_as_a_command", async () => {
  const chat = await mount({ state: names("review", "usage") });
  typeText("/review  바뀐 코드\n둘째 줄");
  expect(commandLine()).toBe("명령으로 보냅니다: /review 글로 바꾸기");
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "command", name: "review", args: "바뀐 코드\n둘째 줄" });
  await chat.answer();
  expect(boxText()).toBe("");
  expect(commandLine()).toBeUndefined();
  // With nothing behind it the name gets its mark as it goes.
  typeText("/usage");
  expect(commandLine()).toBeUndefined();
  chat.press();
  await chat.sent(2);
  expect(chat.params().content).toEqual({ type: "command", name: "usage", args: "" });
});

test("a command turned into a text goes as one, and the box keeps the focus", async () => {
  const chat = await mount({ state: names("review") });
  act(() => chat.box().focus());
  typeText("/review a");
  // The browser moves the focus to a button as it is pressed, unless it is kept from it.
  expect(fireEvent.mouseDown(button(/^글로 바꾸기$/))).toBe(false);
  fireEvent.click(button(/^글로 바꾸기$/));
  expect(commandLine()).toBeUndefined();
  expect(chat.box()).toHaveFocus();
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "/review a" });
});

test("a_pasted_slash_line_goes_as_text", async () => {
  const chat = await mount({ state: names("usage") });
  pasteText("/usage 12% of the disk");
  typeText(" 이게 뭐지");
  expect(commandLine()).toBeUndefined();
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "/usage 12% of the disk 이게 뭐지" });
});

test.each([["the list of commands is there"], ["the list is not there yet"]])(
  "a_returned_command_is_sent_as_a_command, %s",
  async (list) => {
    const chat = await mount({ state: list.includes("not") ? {} : names("review", "usage") });
    act(() => intoDraft("c", "/review a", "review"));
    expect(boxText()).toBe("/review a");
    expect(commandLine()).toBe("명령으로 보냅니다: /review 글로 바꾸기");
    chat.press();
    await chat.sent(1);
    expect(chat.params().content).toEqual({ type: "command", name: "review", args: "a" });
  },
);

/** A look at another tab. */
async function awayAndBack(chat: Awaited<ReturnType<typeof mount>>, state: Partial<ChatConversation>) {
  chat.view.rerender(<RpcProvider client={chat.wire.client}>{null}</RpcProvider>);
  chat.show({ state });
}

test("a_pasted_slash_line_stays_text_after_the_tab_was_hidden", async () => {
  const chat = await mount({ state: names("usage") });
  pasteText("/usage 12%");
  await awayAndBack(chat, names("usage"));
  expect(boxText()).toBe("/usage 12%");
  expect(commandLine()).toBeUndefined();
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "/usage 12%" });
});

test("a_half_typed_command_gets_its_mark_after_the_tab_was_hidden", async () => {
  const chat = await mount({ state: names("review") });
  typeText("/revi");
  await awayAndBack(chat, names("review"));
  typeText("ew ");
  expect(commandLine()).toBe("명령으로 보냅니다: /review 글로 바꾸기");
});

test("a_text_and_a_command_are_two_requests", async () => {
  const chat = await mount();
  typeText("/x a");
  chat.press();
  await chat.sent(1);
  const first = chat.params();
  expect(first.content).toEqual({ type: "text", text: "/x a" });
  await chat.lose();
  chat.show({ state: names("x") });
  // Of the list alone it would not be one: the user writes it again.
  chat.type("/x a");
  expect(commandLine()).toBe("명령으로 보냅니다: /x 글로 바꾸기");
  chat.press();
  await chat.sent(2);
  expect(chat.params().content).toEqual({ type: "command", name: "x", args: "a" });
  expect(chat.params().requestId).not.toBe(first.requestId);
  // As a text again it is the first request.
  await chat.lose();
  fireEvent.click(button(/^글로 바꾸기$/));
  chat.press();
  await chat.sent(3);
  expect(chat.params()).toMatchObject({ requestId: first.requestId, content: first.content });
});

test("a list that comes while a text is on its way does not keep the text in the box", async () => {
  const chat = await mount({ state: { process: "off" } });
  typeText("/x a");
  chat.press();
  await chat.sent(1);
  // The instruction opened the tool, which then told of its commands.
  chat.show({ state: names("x") });
  await chat.answer();
  expect(boxText()).toBe("");
  typeText("/x b");
  expect(commandLine()).toBe("명령으로 보냅니다: /x 글로 바꾸기");
});

const TOLD = "로그인처럼 터미널 화면이 필요한 명령은 여기에 없습니다.";
const suggestLine = () => screen.queryByText(TOLD, { exact: false });
const candidates = () => screen.queryAllByRole("option").map((option) => option.textContent);

test("the_line_of_the_command_is_there_whenever_one_goes_out", async () => {
  const chat = await mount({ state: names("re", "rev") });
  typeText("/re a");
  expect([commandLine(), suggestLine()]).toEqual(["명령으로 보냅니다: /re 글로 바꾸기", null]);
  act(() => chatEditor().dispatch({ selection: { anchor: 3 } }));
  typeText("v");
  await waitFor(() => expect(candidates()).toEqual(["/rev"]));
  // Marked at once, while the cursor is still in the word: what is said of the search gives way.
  expect([commandLine(), suggestLine()]).toEqual(["명령으로 보냅니다: /rev 글로 바꾸기", null]);
  pressKey({ key: "Backspace" });
  pressKey({ key: "Backspace" });
  await waitFor(() => expect(candidates()).toEqual(["/re", "/rev"]));
  expect([commandLine(), suggestLine()]).toEqual([undefined, expect.anything()]);
  typeText("e");
  await waitFor(() => expect(commandLine()).toBe("명령으로 보냅니다: /re 글로 바꾸기"));
  // As a text it is not completed to a command either.
  fireEvent.click(button(/^글로 바꾸기$/));
  expect([candidates(), commandLine(), suggestLine()]).toEqual([[], undefined, null]);
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "/re a" });
});

test("another_task_offers_its_own_commands_only", async () => {
  const chat = await mount({ state: names("review", "rename") });
  typeText("/re");
  await waitFor(() => expect(candidates()).toEqual(["/review", "/rename"]));
  chat.show({ task: chatTask("d"), state: names("reset") });
  expect([candidates(), suggestLine()]).toEqual([[], null]);
  typeText("/re");
  await waitFor(() => expect(candidates()).toEqual(["/reset"]));
  expect(draftOf("c").text).toBe("/re");
});

test("a conversation that is read again leaves the list as it is", async () => {
  const chat = await mount({ state: names("review") });
  typeText("/");
  await waitFor(() => expect(candidates()).toEqual(["/review"]));
  const [drawn] = screen.getAllByRole("option");
  chat.show({ state: { ...names("review"), turn } });
  await act(() => new Promise<void>((done) => setTimeout(done, 80)));
  expect(screen.getAllByRole("option")).toEqual([drawn]);
});
