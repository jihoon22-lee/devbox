import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatConversation, ChatFailure, ChatPending, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import buttonStyles from "../../../ui/Button.module.css";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts, useSending } from "../detail/drafts";
import type { AgentTask } from "../model";
import { chatTask } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { forgetWindow } from "./submission";
import { row as instruction } from "./test-composer";
import { fakeLayout } from "./test-layout";
import { history, line, mountTab as mount, said, silence } from "./test-tab";
import { boxText, pressKey, requestRow, sizedList, typeText } from "./testing";
import { forgetChanges } from "./useConfigure";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
  forgetChanges();
});
afterEach(cleanup);

const turn = { id: "t1", by: "user" as const, startedMs: 1 };
const setting = (state: ChatPending["state"]): Partial<ChatConversation> => ({
  pending: [{ key: "model", value: "m", state, message: null, atMs: 1 }],
});
const paused = (reason: "trust" | "user"): Partial<ChatConversation> => ({
  queue: { paused: reason, direct: null, items: reason === "user" ? [instruction("w", { state: "queued" })] : [] },
});
const failed = chatTask("c", "failed");
const primaries = () =>
  [...document.querySelectorAll(`[data-chat] .${buttonStyles.primary}`)].map((each) => each.textContent);

describe("one button is the way forward", () => {
  beforeEach(() => void fakeLayout());
  test.each<[number, string, Partial<ChatConversation>, (AgentTask | "silent")?]>([
    [4, "같은 지시로 새 작업", { generation: 0, process: "off" }, failed],
    [5, "재연결", { process: "off", failure: { type: "lost" } }, failed],
    [5, "터미널에서 새로 시작", { process: "off", failure: { type: "open", why: { type: "gone" } } }, failed],
    [6, "재연결", { process: "unknown" }],
    [7, "전송 예약", { process: "starting" }],
    [8, "재연결", { turn, stopping: 1 }, "silent"],
    [9, "전송 예약", { turn, stopping: 1 }],
    [10, "전송 예약", { turn, compacting: 1, requests: [1] }],
    [11, "요청 보기", { turn, requests: [1] }],
    [12, "전송 예약", { turn }],
    [12, "계속", { turn, ...paused("user") }],
    [13, "전송 예약", { compacting: 1 }],
    [13, "재연결", { compacting: 1 }, "silent"],
    [14, "전송 예약", { sending: 1 }],
    [14, "재연결", { sending: 1 }, "silent"],
    [15, "요청 보기", { requests: [1] }],
    [16, "변경 취소", { ...setting("refused"), ...paused("user") }],
    [17, "확인하고 바꾸기", setting("confirm")],
    [18, "계속", { ...setting("waiting"), ...paused("trust") }],
    [19, "재연결", setting("asked"), "silent"],
    [20, "보내기", setting("asked")],
    [21, "보내기", { process: "off" }],
    [22, "보내기", {}],
    [22, "계속", paused("user")],
  ])("row %i: [%s]", async (row, name, state, given) => {
    const asks = row === 10 || row === 11 || row === 15;
    const items = asks ? [...history.items, requestRow(2)] : history.items;
    const task = given === "silent" ? undefined : given;
    await mount({ ...state, requests: asks ? [2] : [] }, task, { ...history, items });
    if (given === "silent") silence();
    if (asks) expect(screen.getByRole("button", { name: "이번만 허용" })).toBeInTheDocument();
    expect(primaries()).toEqual([expect.stringMatching(`^${name}`)]);
  });

  test("while nothing is known, and when it could not be read", async () => {
    const wire = new ProjectWire();
    render(
      <RpcProvider client={wire.client}>
        <ChatTab task={chatTask("c")} />
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
    await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
    expect(primaries()).toEqual([expect.stringMatching("^보내기")]);
    expect(screen.getByRole("button", { name: /^보내기/ })).toBeDisabled();
    await act(async () => {
      wire.fail("agents.timeline");
      wire.fail("agents.conversation");
    });
    expect(line()).toBe("대화의 상태를 읽지 못했습니다");
    expect(primaries()).toEqual(["다시 확인"]);
  });

  test("a closed task has none", async () => {
    await mount({ turn, ...paused("user") }, chatTask("c", "closed"));
    expect(primaries()).toEqual([]);
  });

  test("writing comes before a queue that was stopped", async () => {
    await mount(paused("user"));
    expect(primaries()).toEqual(["계속"]);
    act(() => typeText("글"));
    expect(primaries()).toEqual([expect.stringMatching("^보내기")]);
    expect(screen.getByRole("button", { name: "계속" })).toBeEnabled();
  });
});

const changes = (wire: ProjectWire) =>
  wire.sent.flatMap(({ method }) => (/^agents\.(interrupt|queue|submit)$/.test(`${method}`) ? [method] : []));

test.each<[string, string, string, Partial<ChatConversation>]>([
  [
    "지금 개입",
    "개입하는 중…",
    "agents.submit",
    { turn, features: { steer: true, compact: false, slashText: false, work: false, images: false } },
  ],
  ["보내기", "보내는 중…", "agents.submit", {}],
  ["전송 예약", "전송 예약하는 중…", "agents.submit", { turn }],
  ["변경 취소", "취소하는 중…", "agents.configure", setting("confirm")],
  ["확인하고 바꾸기", "바꾸는 중…", "agents.configure", setting("confirm")],
  ["재연결", "재연결하는 중…", "agents.reopen", { process: "unknown" }],
])("[%s] says '%s' until its answer is there", async (name, waiting, method, state) => {
  const wire = await mount(state);
  act(() => typeText("글"));
  const button = screen.getByRole("button", { name: new RegExp(`^${name}`) });
  const off = () => button.matches(":disabled, [aria-disabled=true]");
  const others = () => screen.getAllByRole("button").flatMap((each) => (each === button ? [] : [each.textContent]));
  const before = others();
  await act(async () => fireEvent.click(button));
  await waitFor(() => expect(button).toHaveTextContent(waiting));
  expect(off()).toBe(true);
  // Only the one that was pressed.
  expect(others()).toEqual(before);
  fireEvent.click(button);
  expect(wire.requests(method)).toHaveLength(1);
  await act(async () => wire.fail(method));
  await waitFor(() => expect(button).toHaveTextContent(name));
  expect(off()).toBe(false);
});

const CHECKING = "지시가 어떻게 되었는지 확인하는 중…";
const listed = () => within(screen.getByRole("region", { name: "예약 목록" }));
/** The state and the rows are read again after an answer was lost. */
async function readAgain(wire: Awaited<ReturnType<typeof mount>>, items: TimelineItem[] = []) {
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(2));
  await wire.become({});
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(2));
  expect(listed().getByText(CHECKING)).toBeInTheDocument();
  await act(async () => wire.reply("agents.timeline", { items, change: 2, more: false }));
}

test("a text whose answer was lost stands on the list until it is seen to have arrived", async () => {
  const wire = await mount();
  act(() => typeText("보낼 글"));
  act(() => pressKey({ key: "Enter", ctrlKey: true }));
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  act(() => useDrafts.getState().set("c", "그 다음 일"));
  await act(async () => wire.fail("agents.submit"));
  expect(boxText()).toBe("그 다음 일");
  expect(listed().getByText("보낼 글")).toBeInTheDocument();
  expect(listed().getByText(CHECKING)).toBeInTheDocument();
  // Nobody can know yet: nothing is offered.
  expect(listed().queryByRole("button")).toBeNull();
  const { requestId } = wire.request("agents.submit").params as { requestId: string };
  const body = { kind: "user", text: "보낼 글", instruction: requestId } as const;
  await readAgain(wire, [{ position: 2, atMs: 2, turn: null, open: false, body, part: 0, shown: null }]);
  expect(screen.queryByRole("region", { name: "예약 목록" })).toBeNull();
  expect(boxText()).toBe("그 다음 일");
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a text that may have arrived in place of the answer is on the list, not in the draft", async () => {
  const wire = await mount({ turn });
  act(() => typeText("대신 할 일"));
  fireEvent.click(screen.getByRole("button", { name: "중단하고 보내기" }));
  const dialog = screen.getByRole("dialog", { name: "중단하고 보낼까요?" });
  await act(async () => fireEvent.click(within(dialog).getByRole("button", { name: "중단하고 보내기" })));
  act(() => useDrafts.getState().set("c", "그 다음 일"));
  await act(async () => wire.reply("agents.interrupt", {}));
  await wire.become({});
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  await act(async () => wire.fail("agents.submit"));
  expect(boxText()).toBe("그 다음 일");
  expect(listed().getByText("대신 할 일")).toBeInTheDocument();
  await readAgain(wire);
  expect(listed().queryByText(CHECKING)).toBeNull();
  expect(listed().getByText(/이미 보냈을 수 있으니 대화에서 확인하세요/)).toBeInTheDocument();
  const back = listed().getByRole("button", { name: "초안으로 옮기기" });
  // Without a connection it cannot be seen whether it arrived meanwhile.
  await act(async () => wire.close());
  expect(back).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(back);
  expect(boxText()).toBe("그 다음 일");
  await act(async () => wire.connect());
  await waitFor(() => expect(back).not.toHaveAttribute("aria-disabled"));
  fireEvent.click(back);
  expect(boxText()).toBe("그 다음 일\n\n대신 할 일");
});

test("closing_the_tab_sends_nothing", async () => {
  const items = [instruction("i1", { state: "queued" }), instruction("i2", { state: "queued" })];
  const wire = await mount({ turn, queue: { paused: null, direct: null, items } });
  // A question that is still out would be taken back with the tab.
  await act(async () => wire.reply("system.info", { homeDir: "/home/u" }));
  const before = wire.sent.length;
  await act(async () => wire.show(null));
  const after = wire.sent.slice(before);
  expect(after.length).toBeGreaterThan(0);
  expect(new Set(after.map(({ type }) => type))).toEqual(new Set(["unsubscribe"]));
  expect(changes(wire)).toEqual([]);
});

test("writing_goes_on_when_the_tool_dies", async () => {
  const wire = await mount({ turn });
  act(() => typeText("다음"));
  await wire.become({ process: "off", failure: { type: "lost" } });
  expect(line()).toContain("답변 중에 도구가 종료되었습니다");
  act(() => typeText(" 일"));
  act(() => pressKey({ key: "Enter", ctrlKey: true }));
  expect(boxText()).toBe("다음 일");
  expect(screen.getByRole("button", { name: /^보내기/ })).toBeDisabled();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "재연결" })));
  expect(wire.requests("agents.reopen")).toHaveLength(1);
  await act(async () => wire.reply("agents.reopen", chatTask("c", "preparing")));
  await wire.become({ generation: 2 });
  expect(changes(wire)).toEqual([]);
  expect(boxText()).toBe("다음 일");
  expect(screen.getByRole("button", { name: /^보내기/ })).toBeEnabled();
});

test.each(["the stop", "the instruction"])("a_stop_and_a_queued_instruction_cross: %s is first", async (first) => {
  const wire = await mount({ turn });
  act(() => typeText("기다릴 글"));
  act(() => pressKey({ key: "Enter", ctrlKey: true }));
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  const { requestId, how } = wire.request("agents.submit").params as { requestId: string; how: unknown };
  expect(how).toEqual({ type: "queue" });
  const queued = instruction(requestId, { state: "queued", content: { type: "text", text: "기다릴 글" } });
  const reply = () => act(async () => wire.reply("agents.submit", queued));
  const stop = { turn, stopping: Date.now(), interrupting: true };
  const queue = (items = [queued]) => ({ queue: { paused: "interrupted" as const, direct: null, items } });
  // Another window has pressed [중단].
  if (first === "the stop") {
    await wire.become({ ...stop, ...queue([]) });
    await reply();
  } else {
    await reply();
    await wire.become({ turn, queue: { paused: null, direct: null, items: [queued] } });
  }
  await wire.become({ ...stop, ...queue() });
  await wire.become(queue());
  // It is still there, in the queue alone, and goes only when the user says so.
  expect(boxText()).toBe("");
  expect(within(screen.getByRole("region", { name: "예약 목록" })).getByText("기다릴 글")).toBeInTheDocument();
  expect(screen.getByText("중단해서 보낼 지시를 멈췄습니다")).toBeInTheDocument();
  expect(primaries()).toEqual(["계속"]);
  expect(changes(wire)).toEqual(["agents.submit"]);
});

test("esc_does_not_interrupt", async () => {
  const wire = await mount({ turn });
  const box = screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
  for (const at of [box, screen.getByRole("button", { name: "중단" }), screen.getByRole("log")])
    fireEvent.keyDown(at, { key: "Escape" });
  await act(async () => {});
  expect(changes(wire)).toEqual([]);
});

test("a button that goes away with the answer hands its focus to the composer", async () => {
  const wire = await mount({ turn });
  const box = screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
  screen.getByRole("button", { name: "중단" }).focus();
  await wire.become({});
  await waitFor(() => expect(box).toHaveFocus());
});

test("the lines at the field say all they have to at once", async () => {
  const wire = await mount({ turn, commands: [{ name: "review", description: "" }] });
  const lines = () => said().map((each) => each.textContent);
  typeText("/re");
  fireEvent.mouseDown(await screen.findByRole("option"));
  typeText("a");
  pressKey({ key: "Enter", ctrlKey: true });
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  await act(async () => {
    const { id } = wire.request("agents.submit", -1);
    wire.deliver({ type: "response", id, error: { code: "agents.command_unknown", detail: { name: "review" } } });
  });
  const refusal = screen.getByRole("alert").textContent;
  expect(lines()).toEqual(["답변 중", "명령으로 보냅니다: /review 글로 바꾸기"]);
  // What is said of a search takes the place of the command's line alone.
  pressKey({ key: "a", ctrlKey: true });
  typeText("/x");
  expect(await screen.findByText("맞는 명령이 없습니다.")).toBeInTheDocument();
  expect(lines()).toEqual(["답변 중", "맞는 명령이 없습니다."]);
  expect(screen.getByRole("alert").textContent).toBe(refusal);
});

test.each<[ChatFailure, string, string, string?]>([
  [{ type: "start", text: "spawn failed" }, "대화를 시작하지 못했습니다", "[재연결]을 누르세요.", "spawn failed"],
  [
    { type: "prepare", code: 2 },
    "준비 명령이 실패했습니다(종료 코드 2)",
    "대화의 출력을 보고 고친 뒤 [재연결]을 누르세요.",
  ],
  [
    { type: "lost" },
    "답변 중에 도구가 종료되었습니다",
    "[재연결]하면 이 대화를 이어서 엽니다. 지시는 저절로 보내지 않습니다.",
  ],
  [
    { type: "open", why: { type: "signIn" } },
    "Claude Code에 로그인하지 않았습니다",
    "새 터미널에서 로그인한 뒤 [재연결]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "gone" } },
    "도구에 이 대화의 기록이 없습니다",
    "[터미널에서 새로 시작]을 누르거나 [같은 지시로 새 작업]으로 다시 시작하세요.",
  ],
  [
    { type: "open", why: { type: "inUse" } },
    "다른 프로그램이 이 대화를 쓰고 있습니다",
    "그 프로그램을 끝낸 뒤 [재연결]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "otherConversation" } },
    "도구가 다른 대화를 열어 아무것도 보내지 않았습니다",
    "[재연결]을 누르세요. 다시 같으면 [터미널에서 새로 시작]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "otherSettings" } },
    "도구가 고른 모델이나 권한을 쓰지 않아 멈췄습니다",
    "모델이나 권한을 다시 고른 뒤 [재연결]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "folderFiles", files: [".codex/config.toml"] } },
    "작업 폴더에 확인하지 않은 도구 설정이 있습니다",
    "[재연결]을 누르면 설정을 쓸지 묻습니다.",
  ],
  [
    { type: "open", why: { type: "folderFiles", files: [] } },
    "이 폴더에서 이 도구를 쓸지 확인하지 않았습니다",
    "[재연결]을 누르면 이 폴더에서 쓸지 묻습니다.",
  ],
  [
    { type: "open", why: { type: "tooOld", version: "0.1" } },
    "도구 버전(0.1)이 낮아 대화를 열 수 없습니다",
    "도구를 업데이트한 뒤 [재연결]을 누르거나 [터미널에서 새로 시작]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "tool", message: "<b>bad</b>" } },
    "도구가 대화를 열지 못했습니다",
    "내용을 확인하고 [재연결]을 누르세요.",
    "<b>bad</b>",
  ],
])("a failure %o says what to do", async (failure, title, next, words) => {
  await mount({ process: "off", failure }, chatTask("c", "failed"));
  await screen.findByText(title);
  const status = said()[0]!;
  expect(within(status).getByText(next)).toBeInTheDocument();
  if (words) expect(within(status).getByText(words)).toBeInTheDocument();
  expect(status.textContent).toBe(title + next + (words ?? ""));
});

test("a failure before the first tool is the task's own", async () => {
  await mount({ process: "off", generation: 0 }, { ...chatTask("c", "failed"), reason: "branch_exists" });
  const status = said()[0]!;
  expect(within(status).getByText("에이전트 작업이 실패했습니다")).toBeInTheDocument();
  expect(within(status).getByText("[같은 지시로 새 작업]으로 다시 시작하세요.")).toBeInTheDocument();
});
