import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatConversation, FolderSettings } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { openNewTerminal } from "../../terminal/newTerminal";
import type { AgentTask } from "../model";
import { chatTask, conversation } from "../test-fixtures";
import { FolderLine } from "./FolderLine";
import { feedOf } from "./feed";
import { fakeClock } from "./test-layout";

vi.mock("../../terminal/newTerminal", async (original) => ({
  ...(await original<object>()),
  openNewTerminal: vi.fn(async () => true),
}));

let later: ReturnType<typeof fakeClock>["later"];
beforeEach(() => {
  vi.mocked(openNewTerminal).mockClear();
  ({ later } = fakeClock());
});
afterEach(cleanup);

const turn = { id: "t", by: "user" as const, startedMs: 1 };
const task = (over: Partial<AgentTask> = {}): AgentTask => ({
  ...chatTask("f"),
  workdir: "/home/me/work",
  branch: "devbox/fix",
  ...over,
});

async function mount(state: Partial<ChatConversation> = {}, on: AgentTask = task(), popout = false) {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, on.id);
  const become = (next: Partial<ChatConversation>) => act(() => feed.accept(conversation(on.id, next)));
  become(state);
  const view = render(
    <RpcProvider client={wire.client}>
      <FolderLine feed={feed} task={on} popout={popout} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("system.info")).toHaveLength(1));
  await act(async () => wire.reply("system.info", { homeDir: "/home/me" }));
  const sent = () => wire.requests("agents.reopen").map((request) => request.params);
  const asked = (count: number) => waitFor(() => expect(sent()).toHaveLength(count));
  return { wire, feed, view, become, sent, asked };
}
const press = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));
const buttons = () => screen.queryAllByRole("button").map((each) => each.textContent);
const trust = { folder: "/p", files: [".tool/settings"], more: 0, without: true, note: null, digest: "d" };
const refuse = (wire: ProjectWire, code: string, detail: unknown = {}) =>
  act(async () =>
    wire.deliver({ type: "response", id: wire.request("agents.reopen", -1).id, error: { code, detail } }),
  );

test("the folder the tool works in, and its branch", async () => {
  await mount();
  // The home folder is told a moment later.
  await waitFor(() =>
    expect(screen.getByTitle("/home/me/work").parentElement).toHaveTextContent(/^~\/work · devbox\/fix$/),
  );
});

test("the base branch where the task has none of its own", async () => {
  await mount({}, task({ branch: null, baseBranch: "main" }));
  // The home folder is told a moment later.
  await waitFor(() => expect(screen.getByTitle("/home/me/work").parentElement).toHaveTextContent(/^~\/work · main$/));
});

test.each<[FolderSettings | null, string | null, string[]]>([
  ["use", "이 폴더의 도구 설정을 씁니다", ["바꾸기", "여기서 터미널 열기"]],
  ["without", "이 폴더의 도구 설정을 쓰지 않습니다", ["바꾸기", "여기서 터미널 열기"]],
  ["notAsked", null, ["폴더 설정 다시 확인", "여기서 터미널 열기"]],
  [null, null, ["여기서 터미널 열기"]],
])("folder settings %s", async (folderSettings, words, names) => {
  const chat = await mount({ folderSettings });
  if (words) expect(chat.view.container).toHaveTextContent(words);
  else expect(chat.view.container).not.toHaveTextContent("도구 설정");
  expect(buttons()).toEqual(names);
});

test("of a tool the user registered only that it is used here is said, and it can be taken back", async () => {
  const chat = await mount({ tool: "registered:goose", folderSettings: "use" });
  expect(chat.view.container).not.toHaveTextContent("도구 설정");
  expect(chat.view.container).toHaveTextContent("이 폴더에서 이 도구를 쓰기로 했습니다");
  expect(buttons()).toEqual(["바꾸기", "여기서 터미널 열기"]);
  await press("바꾸기");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual({ id: "f", generation: 1, askAgain: true });
  await refuse(chat.wire, "agents.folder_trust", {
    ...trust,
    files: [],
    without: false,
    acp: ["goose", "two words", "x\u202e", ""],
  });
  const dialog = screen.getByRole("dialog", { name: "이 폴더에서 이 도구를 쓸까요?" });
  expect(within(dialog).getByRole("button", { name: "이 폴더에서 다시 열기" })).toBeInTheDocument();
  expect(dialog.textContent).toContain('"goose"\n"two words"\n"x\\u{202e}"\n""');
  // No is said with [취소], and yes may cost the conversation.
  expect(dialog).toHaveTextContent("[취소]를 누르면 지금 도구는 그대로이고, 다음에 열 때 다시 묻습니다.");
  expect(dialog).toHaveTextContent("지난 대화를 다시 여는 기능이 없으면 이 대화를 이어 갈 수 없습니다.");
  await press("취소");
  expect(chat.sent()).toHaveLength(1);
});

test("asking again about the folder asks as changing does", async () => {
  const chat = await mount({ folderSettings: "notAsked", generation: 2 });
  await press("폴더 설정 다시 확인");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual({ id: "f", generation: 2, askAgain: true });
  const waiting = screen.getByRole("button", { name: "다시 확인하는 중…" });
  expect(waiting).toHaveAttribute("aria-disabled", "true");
});

test("changing_the_answer_asks_and_reopens", async () => {
  const chat = await mount({ folderSettings: "use" });
  await press("바꾸기");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual({ id: "f", generation: 1, askAgain: true });
  await refuse(chat.wire, "agents.folder_trust", trust);
  await later();
  await act(async () =>
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "설정 없이 다시 열기" })),
  );
  await chat.asked(2);
  expect(chat.sent()[1]).toEqual({ id: "f", generation: 1, askAgain: true, trust: { digest: "d", answer: "without" } });
  await act(async () => chat.wire.reply("agents.reopen", chatTask("f", "preparing")));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});

test("a cancelled question sends nothing more", async () => {
  const chat = await mount({ folderSettings: "without" });
  await press("바꾸기");
  await chat.asked(1);
  await refuse(chat.wire, "agents.folder_trust", trust);
  await press("취소");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(chat.sent()).toHaveLength(1);
  expect(screen.getByRole("status")).toBeEmptyDOMElement();
});

test.each(["use", "without", "notAsked"] as const)("new tasks cannot reuse %s settings", async (folderSettings) => {
  const chat = await mount({ folderSettings, process: "off", needsNewTask: true }, task({ state: "failed" }));
  expect(screen.getByTitle("/home/me/work").parentElement).toHaveTextContent("devbox/fix");
  if (folderSettings !== "notAsked") expect(chat.view.container).toHaveTextContent("이 폴더의 도구 설정을");
  expect(buttons()).toEqual(["여기서 터미널 열기"]);
  expect(chat.sent()).toHaveLength(0);
});

test("a failed first launch withdraws the folder question before an old answer can be sent", async () => {
  const chat = await mount({ folderSettings: "use", needsNewTask: false });
  await press("바꾸기");
  await chat.asked(1);
  await refuse(chat.wire, "agents.folder_trust", trust);
  expect(screen.getByRole("dialog")).toBeVisible();
  chat.become({ head: 2, folderSettings: "use", needsNewTask: true, process: "unknown" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(buttons()).toEqual(["여기서 터미널 열기"]);
  expect(chat.sent()).toHaveLength(1);
});

test("a refusal of the answer is told under the line", async () => {
  const chat = await mount({ folderSettings: "use" });
  await press("바꾸기");
  await chat.asked(1);
  await refuse(chat.wire, "agents.setting_unknown");
  expect(screen.getByRole("status")).toHaveTextContent("지금은 쓸 수 없는 값입니다");
});

test.each<[string, Partial<ChatConversation>]>([
  ["in a turn", { turn }],
  ["while sending", { sending: 1 }],
  ["while opening", { process: "starting" }],
])("nothing is changed %s", async (_, state) => {
  const chat = await mount({ folderSettings: "use", ...state });
  expect(screen.getByRole("button", { name: "바꾸기" })).toHaveAttribute("aria-disabled", "true");
  await press("바꾸기");
  expect(screen.getByRole("status")).toHaveTextContent("답변이 끝난 뒤에 바꿀 수 있습니다.");
  expect(chat.sent()).toHaveLength(0);
});

test.each<[string, Partial<ChatConversation>, string]>([
  ["during a compaction", { compacting: 1 }, "압축이 끝난 뒤에 바꿀 수 있습니다."],
  ["with a request open", { requests: [1] }, "답을 기다리는 요청에 답한 뒤에 바꿀 수 있습니다."],
  [
    "with a setting on its way",
    { pending: [{ key: "model", value: "m", state: "asked", message: null, atMs: 1 }] },
    "바꾼 설정을 확인한 뒤에 바꿀 수 있습니다.",
  ],
])("nothing is changed %s", async (_, state, why) => {
  const chat = await mount({ folderSettings: "use", ...state });
  await press("바꾸기");
  expect(screen.getByRole("status")).toHaveTextContent(why);
  expect(chat.sent()).toHaveLength(0);
});

test("a refusal goes away once the button is free again", async () => {
  const chat = await mount({ folderSettings: "use" });
  await press("바꾸기");
  await chat.asked(1);
  await refuse(chat.wire, "agents.chat_open");
  // What the daemon saw first reaches the screen only now.
  chat.become({ head: 2, folderSettings: "use", compacting: 1 });
  expect(screen.getByRole("status")).toHaveTextContent("이미 연결된 대화입니다");
  chat.become({ head: 3, folderSettings: "use" });
  expect(screen.getByRole("status")).toBeEmptyDOMElement();
});

test.each([["바꾸기"], ["여기서 터미널 열기"]])("a held Enter does not press [%s] again", async (name) => {
  await mount({ folderSettings: "use" });
  const button = screen.getByRole("button", { name });
  // Not prevented, the browser would click the button again.
  expect(fireEvent.keyDown(button, { key: "Enter", repeat: true })).toBe(false);
  expect(fireEvent.keyDown(button, { key: "Enter" })).toBe(true);
  // A held Tab goes on to the next one.
  expect(fireEvent.keyDown(button, { key: "Tab", repeat: true })).toBe(true);
});

test("a_terminal_here_is_another_shell", async () => {
  const chat = await mount({ folderSettings: "use", turn });
  await press("여기서 터미널 열기");
  expect(vi.mocked(openNewTerminal).mock.calls).toEqual([[{ at: { folder: "/home/me/work" } }]]);
  expect(chat.wire.sent.filter((sent) => String(sent.method).startsWith("agents."))).toEqual([]);
});

test("a popout has no terminal button", async () => {
  await mount({ folderSettings: "use" }, task(), true);
  expect(buttons()).toEqual(["바꾸기"]);
});

test("a closed task only says what was", async () => {
  const chat = await mount({ folderSettings: "use" }, task({ state: "closed" }));
  expect(chat.view.container).toHaveTextContent("이 폴더의 도구 설정을 씁니다");
  expect(buttons()).toEqual([]);
});
