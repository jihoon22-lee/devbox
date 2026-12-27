import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask } from "../test-fixtures";
import { forgetMessage } from "./stopAndSend";
import { forgetWindow, intoDraft, returns } from "./submission";
import { button, commandLine, mount, names, type Props, row, turn } from "./test-composer";
import { boxText, composeText, pressKey, typeText } from "./testing";

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
  for (const task of ["c", "d"]) forgetMessage(task);
});
afterEach(cleanup);

const features = { steer: true, compact: false, slashText: false, work: false, images: false };
const answering = { turn, features };
const steer = () => screen.queryByRole("button", { name: "지금 개입" });
const instead = () => screen.queryByRole("button", { name: "중단하고 보내기" });
const labels = () => screen.getAllByRole("button").map((each) => each.textContent);
const steered = (id = "t1") => ({ type: "steer", turn: id });

test.each([
  ["codex", "지금 답변에 이 지시를 보탭니다."],
  ["claude", "도는 명령이 끝나면 이 지시를 보탭니다. 글만 쓰는 중이면 그 답이 끝난 뒤에 이어집니다."],
  ["opencode", "쓰던 글이나 도는 명령이 끝나면 이 지시를 읽습니다."],
  ["antigravity", "쓰던 글이나 도는 명령이 끝나면 이 지시를 읽습니다."],
  ["pi", "도는 도구가 끝나면 이 지시를 보탭니다."],
  ["omp", "바로 보탭니다. 도는 명령은 멈추지 않고 배경에서 이어집니다."],
])("what is sent into an answer of %s is said as the tool takes it", async (tool, words) => {
  const chat = await mount({ state: { ...answering, tool } });
  chat.type("이것도");
  expect(steer()).toHaveAttribute("title", words);
});

test("a text can wait, join the answer, or take its place, in this order", async () => {
  const chat = await mount({ state: answering });
  // All are there before the first letter: none comes then and makes the box narrower.
  expect(labels()).toEqual(["파일 넣기", "전송 예약 Ctrl+Enter", "지금 개입", "중단하고 보내기"]);
  for (const each of [steer()!, instead()!]) {
    expect(each).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(each);
  }
  await act(async () => {});
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(screen.queryByRole("dialog")).toBeNull();
  chat.type("이것도");
  expect(labels()).toEqual(["파일 넣기", "전송 예약 Ctrl+Enter", "지금 개입", "중단하고 보내기"]);
  for (const each of [steer()!, instead()!]) expect(each).not.toHaveAttribute("aria-disabled");
  fireEvent.click(steer()!);
  await chat.sent(1);
  expect(chat.params()).toMatchObject({ content: { type: "text", text: "이것도" }, how: steered() });
  await chat.answer();
  expect(boxText()).toBe("");
  // The tool takes nothing while it answers.
  chat.show({ state: { turn } });
  chat.type("그럼");
  expect(labels()).toEqual(["파일 넣기", "전송 예약 Ctrl+Enter", "중단하고 보내기"]);
  // Nor is there anything to join.
  for (const state of [{ features }, { features, turn, compacting: 1 }, { features, turn, stopping: Date.now() }]) {
    chat.show({ state });
    expect(steer()).toBeNull();
    expect(instead()).toBeNull();
  }
});

describe("after a press the focus is in the writing box", () => {
  test.each<[string, Props["state"]]>([
    ["보내기", {}],
    ["전송 예약", answering],
    ["지금 개입", answering],
  ])("[%s]", async (name, state) => {
    const chat = await mount({ state });
    chat.type("보낼 글");
    const pressed = button(new RegExp(`^${name}`));
    pressed.focus();
    fireEvent.click(pressed);
    expect(chat.box()).toHaveFocus();
    await chat.sent(1);
    await chat.answer();
    expect(boxText()).toBe("");
    expect(chat.box()).toHaveFocus();
  });

  test("a key leaves it there", async () => {
    const chat = await mount();
    chat.type("보낼 글");
    chat.box().focus();
    chat.press();
    await chat.sent(1);
    await chat.answer();
    expect(chat.box()).toHaveFocus();
  });
});

test("[보내기] says that it passes what waits", async () => {
  const items = [row("a", { state: "queued" }), row("b", { state: "queued" }), row("u", { state: "unknown" })];
  const chat = await mount({ state: { queue: { paused: "unknown", direct: null, items } } });
  chat.type("새 글");
  const words = "멈춰 있는 전송 예약 2개보다 먼저 보냅니다";
  expect(button(/^보내기/)).toHaveAttribute("title", words);
  expect(button(/^보내기/)).toHaveAccessibleDescription(words);
  chat.show({ state: { queue: { paused: "unknown", direct: null, items: items.slice(2) } } });
  expect(button(/^보내기/)).not.toHaveAttribute("title");
  // [전송 예약] goes behind them.
  chat.show({ state: { turn, queue: { paused: "user", direct: null, items } } });
  expect(button(/^전송 예약/)).not.toHaveAttribute("title");
});

test("a_command_cannot_steer", async () => {
  const chat = await mount({ state: { ...answering, ...names("review", "usage") } });
  typeText("/review a");
  expect(commandLine()).toContain("/review");
  expect(steer()).toBeNull();
  expect(instead()).toBeInTheDocument();
  // A name with nothing behind it gets its mark as the button is pressed: then it is a command as well.
  chat.type("/usage");
  expect(commandLine()).toBeUndefined();
  fireEvent.click(steer()!);
  await act(async () => {});
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(commandLine()).toContain("/usage");
  expect(steer()).toBeNull();
  expect(boxText()).toBe("/usage");
});

describe.each(["review", "My Skill"])("the command /%s, picked from the list", (name) => {
  type Chat = Awaited<ReturnType<typeof mount>>;
  const told = names("compact", name);
  const byKey = async (chat: Chat) => chat.press();
  const stopFirst = async (chat: Chat) => {
    fireEvent.click(instead()!);
    expect(screen.queryByRole("dialog")).toBeNull();
    // The intent reaches storage under the draft lock before the request leaves.
    await waitFor(() => expect(chat.wire.requests("agents.interrupt")).toHaveLength(1));
    await act(async () => chat.wire.reply("agents.interrupt", {}));
    chat.show({ state: told });
  };
  // [지금 개입] is not there: a command cannot join an answer.
  test.each<[string, Props["state"], (chat: Chat) => Promise<void>, string]>([
    ["보내기", {}, byKey, "send"],
    ["전송 예약", answering, byKey, "queue"],
    ["중단하고 보내기", answering, stopFirst, "send"],
  ])("a_picked_command_goes_out_as_one_and_again_as_it_was_sent, by %s", async (_, state, go, how) => {
    const chat = await mount({ state: { ...state, ...told } });
    typeText(`/${name.slice(0, 2).toLowerCase()}`);
    await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(1));
    fireEvent.mouseDown(screen.getByRole("option"));
    typeText("a b");
    expect(boxText()).toBe(`/${name} a b`);
    expect(commandLine()).toContain(`/${name}`);
    expect(steer()).toBeNull();
    await go(chat);
    await chat.sent(1);
    const first = chat.params();
    expect(first).toMatchObject({ content: { type: "command", name, args: "a b" }, how: { type: how } });
    // The line is lost before the answer: the next press repeats it, also in a window that is opened anew.
    await chat.lose();
    expect(screen.getByRole("alert")).toHaveTextContent("확인하지 못했습니다");
    expect(commandLine()).toContain(`/${name}`);
    chat.press();
    await chat.sent(2);
    expect(chat.params()).toEqual(first);
    chat.view.unmount();
    forgetWindow();
    useSending.setState({ keys: {} });
    const again = await mount({ state: told });
    expect(commandLine()).toContain(`/${name}`);
    again.press();
    await again.sent(1);
    expect(again.params()).toEqual(first);
    await again.answer();
    expect(boxText()).toBe("");
  });
});

test("a_steer_too_late_keeps_the_text", async () => {
  const chat = await mount({ state: answering });
  chat.type("보탤 글");
  fireEvent.click(steer()!);
  await chat.sent(1);
  chat.show({ state: { features } });
  await chat.refuse("agents.turn_over");
  expect(boxText()).toBe("보탤 글");
  expect(screen.getByRole("alert")).toHaveTextContent("개입하려던 답변이 이미 끝났습니다");
  expect(button(/^보내기/)).toBeEnabled();
  expect(labels()).toEqual(["파일 넣기", "보내기 Ctrl+Enter"]);
  // It does not wait in the queue instead.
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
});

test("a steer whose answer was lost goes again with its number and its turn", async () => {
  const chat = await mount({ state: answering });
  chat.type("보탤 글");
  fireEvent.click(steer()!);
  await chat.sent(1);
  const first = chat.params();
  await chat.lose();
  chat.show({ state: { ...answering, turn: { ...turn, id: "t2" } } });
  fireEvent.click(steer()!);
  await chat.sent(2);
  expect(chat.params()).toEqual(first);
  await chat.lose();
  // By the key as well, and in a window that is opened anew.
  chat.view.unmount();
  forgetWindow();
  const again = await mount({ state: answering });
  again.press();
  await again.sent(1);
  expect(again.params()).toMatchObject({ requestId: first.requestId, how: steered() });
});

test("a press names the turn that was on screen, and has no part in a later key", async () => {
  const chat = await mount({ state: answering });
  chat.type("하");
  fireEvent.compositionStart(chat.box());
  composeText("ㄴ");
  // The press ends the composition: its last letter comes after the click.
  fireEvent.click(steer()!);
  fireEvent.compositionEnd(chat.box());
  composeText("나", 1);
  chat.show({ state: { ...answering, turn: { ...turn, id: "t2" } } });
  await chat.sent(1);
  expect(chat.params()).toMatchObject({ content: { type: "text", text: "하나" }, how: steered("t1") });
  await chat.answer();

  chat.type("둘");
  fireEvent.compositionStart(chat.box());
  composeText("ㅅ");
  fireEvent.click(steer()!);
  // Who writes on does not send: the press is over.
  fireEvent.keyDown(chat.box(), { key: "Process", code: "KeyT", keyCode: 229, isComposing: true });
  composeText("세", 1);
  fireEvent.compositionEnd(chat.box());
  await act(async () => new Promise((done) => setTimeout(done, 20)));
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  pressKey({ key: "Enter", ctrlKey: true });
  await chat.sent(2);
  expect(chat.params()).toMatchObject({ content: { type: "text", text: "둘세" }, how: { type: "queue" } });
});

describe.each<[string, Props["state"], string]>([
  ["보내기", {}, "turn_running"],
  ["전송 예약", answering, "chat_changed"],
  ["지금 개입", answering, "turn_over"],
])("a text that [%s] did not send", (name, state, code) => {
  const sent = async () => {
    const chat = await mount({ state });
    chat.type("보낼 글");
    fireEvent.click(button(new RegExp(`^${name}`)));
    await chat.sent(1);
    return chat;
  };

  test.each([
    ["is in the draft once", "보낼 글"],
    ["is in the draft once, that goes on", "보낼 글 그리고 더"],
    ["is at the end of another draft", "다시 쓴 글", "다시 쓴 글\n\n보낼 글"],
    ["is at the end of a draft that only begins alike", "보낼 글자", "보낼 글자\n\n보낼 글"],
  ])("%s after a refusal", async (_name, draft, kept = draft) => {
    const chat = await sent();
    chat.type(draft);
    await chat.refuse(`agents.${code}`);
    expect(boxText()).toBe(kept);
    expect(returns("c")).toEqual([]);
    const said = screen.getByRole("alert").textContent!;
    expect(said).not.toContain("이미 보냈을 수 있으니");
    expect(said.endsWith(" 앞의 글은 지금 쓰던 글 끝에 넣었습니다.")).toBe(kept !== draft);
  });

  test("keeps a refused instruction separately while the new draft is composing", async () => {
    const chat = await sent();
    chat.type("다시 쓴 글");
    fireEvent.compositionStart(chat.box());
    composeText("하");
    await chat.refuse(`agents.${code}`);
    expect(boxText()).toBe("다시 쓴 글하");
    fireEvent.compositionEnd(chat.box());
    expect(returns("c")).toMatchObject([{ text: "보낼 글", notSent: true }]);
    expect(screen.getByRole("alert")).toHaveTextContent("앞의 글은 따로 보관했습니다.");
    expect(screen.getByRole("alert")).not.toHaveTextContent("이미 보냈을 수 있으니");
  });

  test("may have arrived after a lost answer, and is not added to another draft", async () => {
    const chat = await sent();
    chat.type("다시 쓴 글");
    const { requestId } = chat.params();
    await chat.lose();
    expect(boxText()).toBe("다시 쓴 글");
    expect(returns("c")).toEqual([{ instruction: requestId, text: "보낼 글" }]);
    expect(screen.getByRole("alert").textContent).toBe(
      "앞의 지시를 보냈는지 확인하지 못했습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.",
    );
    // Seen to have arrived: it stands in the queue now.
    chat.show({ state: { ...state, queue: { paused: null, direct: null, items: [row(requestId)] } } });
    await waitFor(() => expect(returns("c")).toEqual([]));
    expect(boxText()).toBe("다시 쓴 글");
  });
});

describe("an instruction that is seen while another send is on its way", () => {
  const seen = (chat: Awaited<ReturnType<typeof mount>>, id: string) =>
    chat.show({ state: { queue: { paused: null, direct: null, items: [row(id)] } } });

  test("is left to the answer, which takes the whole draft that went out", async () => {
    const chat = await mount();
    chat.type("보낼 글");
    chat.press();
    await chat.sent(1);
    const first = chat.params().requestId;
    await chat.lose();
    act(() => intoDraft("c", "되돌린 글"));
    chat.press();
    await chat.sent(2);
    seen(chat, first);
    expect(boxText()).toBe("보낼 글\n\n되돌린 글");
    await chat.answer();
    expect(boxText()).toBe("");
  });

  test("is cut from the draft once that send has ended, also without an answer", async () => {
    const chat = await mount();
    chat.type("보낼 글");
    chat.press();
    await chat.sent(1);
    act(() => intoDraft("c", "되돌린 글"));
    seen(chat, chat.params().requestId);
    await chat.lose();
    await waitFor(() => expect(boxText()).toBe("되돌린 글"));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

test.each([
  ["withdrawn", "앞서 되돌린 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다."],
  ["accepted", "이미 보낸 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다."],
] as const)("a number that is %s already leaves its text behind the new draft, and says so", async (state, why) => {
  const chat = await mount();
  chat.type("보낼 글");
  chat.press();
  await chat.sent(1);
  await chat.lose();
  // Written again, so it may be meant as a second instruction.
  chat.type("다른 글");
  chat.type("보낼 글");
  chat.press();
  await chat.sent(2);
  chat.type("다시 쓴 글");
  await chat.answer({ state });
  expect(boxText()).toBe("다시 쓴 글\n\n보낼 글");
  expect(screen.getByRole("alert").textContent).toBe(`${why} 앞의 글은 지금 쓰던 글 끝에 넣었습니다.`);
});

test.each(["the answer", "a lost answer and its place in the queue"])(
  "a text that was put behind the one on its way is alone in the box after %s",
  async (told) => {
    const chat = await mount();
    chat.type("보낼 글");
    chat.press();
    await chat.sent(1);
    act(() => intoDraft("c", "되돌린 글"));
    expect(boxText()).toBe("보낼 글\n\n되돌린 글");
    if (told === "the answer") await chat.answer();
    else {
      await chat.lose();
      expect(boxText()).toBe("보낼 글\n\n되돌린 글");
      const items = [row(chat.params().requestId)];
      chat.show({ state: { queue: { paused: null, direct: null, items } } });
    }
    await waitFor(() => expect(boxText()).toBe("되돌린 글"));
    expect(screen.queryByRole("alert")).toBeNull();
  },
);

type Mounted = Awaited<ReturnType<typeof mount>>;
test.each<[string, (chat: Mounted) => Promise<void>, string]>([
  ["a refusal", (chat) => chat.refuse("agents.turn_running"), "보낼 글"],
  ["that it was withdrawn", (chat) => chat.answer({ state: "withdrawn" }), "보낼 글"],
  ["that it is sent", (chat) => chat.answer(), ""],
])("the next answer to the same number settles the text that may have arrived: %s", async (_name, answer, left) => {
  const chat = await mount();
  chat.type("보낼 글");
  chat.press();
  await chat.sent(1);
  chat.type("다시 쓴 글");
  await chat.lose();
  const { requestId } = chat.params();
  expect(returns("c")).toHaveLength(1);
  chat.type("보낼 글");
  chat.press();
  await chat.sent(2);
  expect(chat.params().requestId).toBe(requestId);
  await answer(chat);
  expect(returns("c")).toEqual([]);
  expect(boxText()).toBe(left);
});

test("the key sends as the button said when it was pressed, also after the last letter", async () => {
  const chat = await mount();
  chat.type("하");
  fireEvent.compositionStart(chat.box());
  composeText("ㄴ");
  expect(button(/^보내기/)).toBeEnabled();
  const key = { code: "Enter", keyCode: 229, ctrlKey: true, isComposing: true };
  fireEvent.keyDown(chat.box(), { key: "Process", ...key });
  // The tool starts to answer by itself before the letter is in.
  chat.show({ state: { turn } });
  expect(button(/^전송 예약/)).toBeEnabled();
  // The key is still down.
  fireEvent.keyDown(chat.box(), { key: "Process", ...key, repeat: true });
  composeText("나", 1);
  fireEvent.compositionEnd(chat.box());
  fireEvent.keyUp(chat.box(), { key: "Enter", code: "Enter" });
  await chat.sent(1);
  expect(chat.params()).toMatchObject({ content: { type: "text", text: "하나" }, how: { type: "send" } });
  // It is not turned into a reservation: the daemon refuses it, and the next press reserves.
  await chat.refuse("agents.turn_running");
  chat.press();
  await chat.sent(2);
  expect(chat.params().how).toEqual({ type: "queue" });
});

test("two_windows_send_at_once", async () => {
  const chat = await mount();
  chat.type("이 창의 글");
  chat.press();
  await chat.sent(1);
  // The other window's text went first: it empties the draft they share, and the turn is there.
  const stored = (text: string) => JSON.stringify({ state: { text: { c: text }, marks: {} }, version: 0 });
  const event = { key: "devbox.agentDrafts", oldValue: stored("다른 창의 글"), newValue: stored("") };
  act(() => void window.dispatchEvent(new StorageEvent("storage", event)));
  chat.show({ state: { turn } });
  await chat.refuse("agents.turn_running");
  expect(boxText()).toBe("이 창의 글");
  expect(button(/^전송 예약/)).toBeEnabled();
  expect(chat.wire.requests("agents.submit")).toHaveLength(1);
});

test("nothing_is_sent_without_a_connection", async () => {
  const chat = await mount({ state: answering });
  chat.type("쓴 글");
  await act(async () => chat.wire.close());
  chat.press();
  fireEvent.submit(chat.box().closest("form")!);
  fireEvent.click(steer()!);
  fireEvent.click(instead()!);
  expect(button(/^전송 예약/)).toBeDisabled();
  expect(steer()).toHaveAttribute("aria-disabled", "true");
  expect(instead()).toHaveAttribute("aria-disabled", "true");
  expect(screen.queryByRole("dialog")).toBeNull();
  await act(async () => chat.wire.connect());
  await waitFor(() => expect(button(/^전송 예약/)).toBeEnabled());
  expect(boxText()).toBe("쓴 글");
  for (const method of ["agents.submit", "agents.interrupt"]) expect(chat.wire.requests(method)).toHaveLength(0);
});

describe("[중단하고 보내기]", () => {
  const dialog = () => screen.getByRole("dialog", { name: "중단하고 보낼까요?" });
  const ask = async () => {
    fireEvent.click(instead()!);
    return dialog();
  };
  const replace = async () => {
    await act(async () => fireEvent.click(instead()!));
    expect(screen.queryByRole("dialog")).toBeNull();
  };

  test("stop and send warns when this tool ends running subagents", async () => {
    const work = [{ id: "a", command: "research", process: false, subagent: true }];
    const chat = await mount({ state: { turn, work, features: { ...features, stopsSubagents: true } } });
    chat.type("대신 할 일");
    expect(await ask()).toHaveTextContent(
      "답변을 중단하면 도구가 따로 실행 중인 에이전트도 끝납니다. 따로 실행 중인 명령은 계속됩니다.",
    );
  });

  test("asks first for tool subagents, and a cancelled one changes nothing", async () => {
    const chat = await mount({
      state: {
        turn,
        work: [{ id: "a", command: "research", process: false, subagent: true }],
        features: { ...features, stopsSubagents: true },
      },
    });
    chat.type("대신 할 일");
    expect(await ask()).toHaveTextContent(
      "지금 답변을 중단하고, 끝난 것을 확인한 뒤 이 지시 하나를 보냅니다. 예약한 지시는 멈춘 채로 남습니다.",
    );
    expect(within(dialog()).getByRole("button", { name: "취소" })).toHaveFocus();
    await act(async () => fireEvent.click(within(dialog()).getByRole("button", { name: "취소" })));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(chat.wire.requests("agents.interrupt")).toHaveLength(0);
    expect(boxText()).toBe("대신 할 일");
  });

  test("locks the buttons until it is sent, and the text can be changed", async () => {
    const chat = await mount({ state: answering });
    chat.type("대신 할 일");
    await replace();
    expect(labels()).toEqual(["파일 넣기", "중단하고 보내는 중…"]);
    expect(button(/^중단하고 보내는 중…$/)).toBeDisabled();
    chat.press();
    await act(async () => chat.wire.reply("agents.interrupt", {}));
    chat.show({ state: { turn, stopping: Date.now(), interrupting: true } });
    expect(labels()).toEqual(["파일 넣기", "중단하고 보내는 중…"]);
    chat.type("고친 글");
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
    chat.show({});
    await chat.sent(1);
    expect(chat.params()).toMatchObject({ content: { type: "text", text: "대신 할 일" }, how: { type: "send" } });
    await chat.answer();
    expect(boxText()).toBe("고친 글");
    expect(button(/^보내기/)).toBeEnabled();
    expect(chat.wire.requests("agents.interrupt")).toHaveLength(1);
  });

  test("it_goes_on_while_the_tab_is_hidden", async () => {
    const chat = await mount({ state: answering });
    act(() => useDrafts.getState().set("d", "d의 글"));
    chat.type("대신 할 일");
    await replace();
    // Another task, and then no conversation at all.
    chat.show({ task: chatTask("d") });
    expect(button(/^보내기/)).toBeEnabled();
    chat.view.rerender(<RpcProvider client={chat.wire.client}>{null}</RpcProvider>);
    await act(async () => chat.wire.reply("agents.interrupt", {}));
    await act(async () => chat.become({}));
    await chat.sent(1);
    expect(chat.params()).toMatchObject({ id: "c", content: { type: "text", text: "대신 할 일" } });
    await chat.answer();
    expect(useDrafts.getState().text).toEqual({ c: "", d: "d의 글" });
    expect(chat.wire.requests("agents.submit")).toHaveLength(1);
  });

  test("a stop that is not confirmed sends nothing and says so until the next press", async () => {
    const chat = await mount({ state: answering });
    chat.type("대신 할 일");
    await replace();
    chat.show({});
    await chat.refuse("agents.turn_over", "agents.interrupt");
    expect(screen.getByRole("alert").textContent).toBe(
      "중단을 확인하지 못해 보내지 않았습니다. 지금 상태를 보고 다시 보내세요.",
    );
    expect(boxText()).toBe("대신 할 일");
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
    chat.press();
    await chat.sent(1);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  test("what was said of a press before it is gone, and only its own end is told", async () => {
    const chat = await mount({ state: answering });
    chat.type("대신 할 일");
    const refusedSteer = async (count: number) => {
      fireEvent.click(steer()!);
      await chat.sent(count);
      await chat.refuse("agents.steer_unavailable");
      expect(screen.getByRole("alert")).toHaveTextContent("지금은 개입할 수 없습니다");
    };
    await refusedSteer(1);
    await replace();
    expect(screen.queryByRole("alert")).toBeNull();
    await chat.refuse("agents.turn_over", "agents.interrupt");
    expect(screen.getByRole("alert").textContent).toBe(
      "중단을 확인하지 못해 보내지 않았습니다. 지금 상태를 보고 다시 보내세요.",
    );
    // The other way round as well.
    await refusedSteer(2);
    await replace();
    await act(async () => chat.wire.reply("agents.interrupt", {}));
    chat.show({});
    await chat.sent(3);
    await chat.answer();
    expect(boxText()).toBe("");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  test("an answer lost after it was sent says nothing once the instruction was seen", async () => {
    const chat = await mount({ state: answering });
    chat.type("대신 할 일");
    await replace();
    await act(async () => chat.wire.reply("agents.interrupt", {}));
    chat.show({});
    await chat.sent(1);
    const { requestId } = chat.params();
    await chat.lose();
    expect(screen.getByRole("alert")).toHaveTextContent("확인하지 못했습니다");
    const items = [row(requestId)];
    chat.show({ state: { queue: { paused: null, direct: null, items } } });
    await waitFor(() => expect(boxText()).toBe(""));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
