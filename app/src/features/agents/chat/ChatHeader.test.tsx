import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatConversation, SettingKey } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import * as tabs from "../../../workbench/open";
import { ProjectWire } from "../../projects/test-wire";
import type { AgentTask } from "../model";
import { chatTask, conversation } from "../test-fixtures";
import { ChatHeader } from "./ChatHeader";
import { feedOf } from "./feed";
import * as views from "./settingView";
import { fakeClock } from "./test-layout";
import { nextFrame, openRow, timelinePage, wired } from "./testing";

vi.mock("./settingView", async (original) => {
  const actual = await original<typeof views>();
  return { ...actual, settingView: vi.fn(actual.settingView) };
});

let later: ReturnType<typeof fakeClock>["later"];
beforeEach(() => {
  ({ later } = fakeClock());
});
afterEach(cleanup);

const MODELS = [
  { value: "a", label: "A", efforts: ["low", "high"], isDefault: true },
  { value: "b", label: "B", efforts: ["low", "high"], isDefault: false },
  { value: "slow", label: "느린 모델", efforts: ["low"], isDefault: false },
];
const PERMISSIONS = [
  { value: "ask", label: "실행 전에 묻기", note: "명령마다 먼저 묻습니다" },
  { value: "all", label: "모두 허용", note: "묻지 않고 씁니다" },
];
const uses = (value: string) => ({ permission: { value, detail: "" } });
const turn = { id: "t", by: "user" as const, startedMs: 1 };

/** Each test has a task of its own: what became of the last change is kept for the window. */
let tasks = 0;
async function mount(state: Partial<ChatConversation> = {}, over: Partial<AgentTask> = {}) {
  const wire = new ProjectWire();
  const task: AgentTask = { ...chatTask(`c${++tasks}`), ...over };
  const feed = feedOf(wire.client, task.id);
  const all = (next: Partial<ChatConversation>) =>
    conversation(task.id, { models: MODELS, permissions: PERMISSIONS, settingsVersion: 3, ...next });
  const become = (next: Partial<ChatConversation>) => act(() => feed.accept(all(next)));
  become(state);
  const view = render(
    <RpcProvider client={wire.client}>
      <ChatHeader key={task.id} feed={feed} task={task} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const sent = () => wire.requests("agents.configure").map((request) => request.params);
  const asked = (count: number) => waitFor(() => expect(sent()).toHaveLength(count));
  const answer = (next: Partial<ChatConversation>) => act(async () => wire.reply("agents.configure", all(next)));
  const refuse = (code: string, detail = {}) =>
    act(async () =>
      wire.deliver({ type: "response", id: wire.request("agents.configure", -1).id, error: { code, detail } }),
    );
  const set = (key: SettingKey, value: string | null, version = 3) => ({
    id: task.id,
    generation: 1,
    version,
    change: { type: "set", key, value },
  });
  return { wire, feed, task, become, sent, asked, answer, refuse, set, view };
}
const head = () => screen.getByRole("group", { name: "대화 설정" });
const button = (key: string) => within(head()).getByRole("button", { name: new RegExp(`^${key}: `) });
const text = (key: string) => button(key).textContent;
const open = (key: string) => fireEvent.keyDown(button(key), { key: "Enter" });
/** Picks from the list of a setting. */
const pick = async (key: string, name: string) => {
  open(key);
  await act(async () => fireEvent.click(screen.getByRole("menuitemradio", { name })));
};
const press = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));
const dialog = (name: string) => screen.getByRole("dialog", { name });

test("the_running_turn_never_shows_the_new_model", async () => {
  const state = { turn, reported: { model: "a" }, carried: {} };
  const chat = await mount(state);
  expect(text("모델")).toBe("모델: A");
  await pick("모델", "B");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual(chat.set("model", "b"));
  // Not even before the answer.
  expect(text("모델")).toBe("모델: A");
  const chosen = { chosen: { model: "b" }, settingsVersion: 4 };
  await chat.answer({ ...state, ...chosen });
  expect(text("모델")).toBe("모델: 지금 A · 다음 지시부터 B");
  chat.become({ ...chosen, reported: { model: "a" }, carried: {} });
  expect(text("모델")).toBe("모델: 지금 A · 다음 지시부터 B");
  chat.become({ ...chosen, reported: { model: "b" }, carried: { model: "b" } });
  expect(text("모델")).toBe("모델: B");
});

test("a late model change stays with the conversation that asked for it", async () => {
  const chat = await mount({ reported: { model: "a" } });
  await pick("모델", "B");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual(chat.set("model", "b"));

  const other = chatTask("other");
  const feed = feedOf(chat.wire.client, other.id);
  const before = conversation(other.id, { models: MODELS, reported: { model: "a" }, settingsVersion: 3 });
  feed.accept(before);
  chat.view.rerender(
    <RpcProvider client={chat.wire.client}>
      <ChatHeader key={other.id} feed={feed} task={other} />
    </RpcProvider>,
  );
  await chat.answer({ chosen: { model: "b" }, reported: { model: "b" }, settingsVersion: 4 });
  expect(chat.feed.conversation()?.chosen.model).toBe("b");
  expect(feed.conversation()).toEqual(before);
  expect(text("모델")).toBe("모델: A");
  expect(chat.sent()).toHaveLength(1);
});

test("a_wider_permission_is_asked_about", async () => {
  const chat = await mount({ reported: uses("ask") });
  await pick("권한", "모두 허용");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual(chat.set("permission", "all"));
  await chat.refuse("agents.setting_widens");
  expect(dialog("권한을 넓힐까요?")).toHaveTextContent(
    "지금: 실행 전에 묻기 바꾼 뒤: 모두 허용 묻지 않고 씁니다 이 대화에만 적용합니다.",
  );
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  await press("취소");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(chat.sent()).toHaveLength(1);
  expect(text("권한")).toBe("권한: 실행 전에 묻기");
  expect(button("권한")).toHaveFocus();
  expect(screen.queryByRole("alert")).toBeNull();

  await pick("권한", "모두 허용");
  await chat.asked(2);
  expect(chat.sent()[1]).toEqual(chat.set("permission", "all"));
  await chat.refuse("agents.setting_widens");
  await later();
  await press("권한 넓히기");
  await chat.asked(3);
  expect(chat.sent()[2]).toEqual({ ...chat.set("permission", "all"), widen: true });
  await chat.answer({ chosen: { permission: "all" }, reported: uses("ask"), settingsVersion: 4 });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(text("권한")).toBe("권한: 지금 실행 전에 묻기 · 다음 지시부터 모두 허용");
  expect(button("권한")).toHaveFocus();
});

test("the tool's own setting may be wider, and an open request keeps its own answer", async () => {
  const state = { reported: uses("ask"), chosen: { permission: "ask" }, carried: { permission: "ask" }, requests: [7] };
  const chat = await mount(state);
  await pick("권한", "도구 설정대로");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual(chat.set("permission", null));
  await chat.refuse("agents.setting_widens");
  expect(dialog("권한을 넓힐까요?")).toHaveTextContent(
    "바꾼 뒤: 도구 설정대로 도구 설정에 적힌 권한을 씁니다. 지금보다 넓을 수 있습니다. 이 대화에만 적용합니다. 지금 답을 기다리는 요청에는 따로 답해야 합니다.",
  );
});

test("another_window_changed_it_while_asking", async () => {
  const chat = await mount({ reported: uses("ask") });
  await pick("권한", "모두 허용");
  await chat.asked(1);
  await chat.refuse("agents.setting_widens");
  chat.become({ reported: uses("ask"), chosen: { permission: "ask" }, settingsVersion: 4 });
  await later();
  await press("권한 넓히기");
  await chat.asked(2);
  expect(chat.sent()[1]).toEqual({ ...chat.set("permission", "all", 3), widen: true });
  await chat.refuse("agents.settings_changed", { version: 4 });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("alert")).toHaveTextContent("그 사이 설정이 바뀌었습니다");
  await later(1000);
  expect(chat.sent()).toHaveLength(2);
  // Said until the next change.
  await pick("권한", "모두 허용");
  expect(screen.queryByRole("alert")).toBeNull();
  await chat.asked(3);
  expect(chat.sent()[2]).toEqual(chat.set("permission", "all", 4));
});

test("an_unknown_permission_is_not_called_wider", async () => {
  const chat = await mount({ reported: { permission: { detail: "Build" } } });
  expect(text("권한")).toBe("권한: 도구 설정대로");
  await pick("권한", "실행 전에 묻기");
  await chat.asked(1);
  await chat.refuse("agents.setting_widens");
  expect(dialog("권한을 바꿀까요?")).toHaveTextContent(
    "지금: 도구 설정대로 지금 권한을 목록과 견줄 수 없어 확인합니다. 바꾼 뒤: 실행 전에 묻기",
  );
  expect(screen.getByRole("button", { name: "권한 바꾸기" })).toBeInTheDocument();
  await press("취소");

  chat.become({
    reported: { permission: { detail: "Build" } },
    chosen: { permission: "ask" },
    carried: { permission: "ask" },
  });
  await pick("권한", "도구 설정대로");
  await chat.asked(2);
  await chat.refuse("agents.setting_widens");
  expect(dialog("권한을 넓힐까요?")).toBeInTheDocument();
});

// The daemon compares with what was chosen then, not with what the ended tool used.
test.each<[string, Partial<ChatConversation>, string, string, string]>([
  [
    "nothing chosen",
    { reported: uses("ask") },
    "모두 허용",
    "권한을 바꿀까요?",
    "지금: 도구 설정대로 지금 권한을 목록과 견줄 수 없어 확인합니다. 바꾼 뒤: 모두 허용",
  ],
  [
    "nothing chosen, and narrower than what the tool used",
    { reported: uses("all") },
    "실행 전에 묻기",
    "권한을 바꿀까요?",
    "지금: 도구 설정대로 지금 권한을 목록과 견줄 수 없어 확인합니다. 바꾼 뒤: 실행 전에 묻기",
  ],
  [
    "a chosen one that the tool did not use yet",
    { reported: uses("all"), chosen: { permission: "ask" }, carried: { permission: "all" } },
    "모두 허용",
    "권한을 넓힐까요?",
    "지금: 모두 허용 · 다음 지시부터 실행 전에 묻기 바꾼 뒤: 모두 허용",
  ],
])("a tool that is off is asked about by what is compared: %s", async (_name, state, name, title, words) => {
  const chat = await mount({ ...state, process: "off" });
  await pick("권한", name);
  await chat.asked(1);
  await chat.refuse("agents.setting_widens");
  expect(dialog(title)).toHaveTextContent(words);
});

test("a_refused_value_is_never_the_present_one", async () => {
  await mount({
    reported: { model: "a" },
    pending: [{ key: "model", value: "b", state: "refused", message: "no", atMs: 1 }],
  });
  expect(text("모델")).toBe("모델: A");
  expect(head()).not.toHaveTextContent("B");
  open("모델");
  expect(screen.getByRole("menuitemradio", { name: "도구 설정대로" })).toHaveAttribute("aria-checked", "true");
});

test("a_model_without_the_chosen_effort", async () => {
  const chat = await mount({ chosen: { effort: "high" }, carried: { effort: "high" }, reported: { model: "a" } });
  await pick("모델", "느린 모델 추론은 도구 설정대로");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual(chat.set("effort", null, 3));
  await chat.answer({ settingsVersion: 4 });
  await chat.asked(2);
  expect(chat.sent()[1]).toEqual(chat.set("model", "slow", 4));
  // The first one stays.
  await chat.refuse("agents.settings_changed", { version: 5 });
  expect(screen.getByRole("alert")).toHaveTextContent("추론은 도구 설정대로 바뀌었습니다.");
  expect(screen.getByRole("alert")).toHaveTextContent("그 사이 설정이 바뀌었습니다");
  expect(chat.sent()).toHaveLength(2);
  expect(chat.feed.conversation()!.chosen).toEqual({});
});

test("a model is not sent if its effort could not be reset", async () => {
  const chat = await mount({ chosen: { effort: "high" } });
  await pick("모델", "느린 모델 추론은 도구 설정대로");
  await chat.asked(1);
  await chat.refuse("agents.settings_changed", { version: 5 });
  expect(chat.sent()).toHaveLength(1);
});

test.each<[string, Partial<ChatConversation>, string]>([
  ["모델", { models: null }, "도구가 모델 목록을 알려 주면 고를 수 있습니다."],
  ["모델", { models: [] }, "이 도구에서는 모델을 바꿀 수 없습니다."],
  ["추론", { models: null }, "이 모델이 받는 추론 수준을 아직 모릅니다."],
  ["추론", { models: [{ ...MODELS[0]!, efforts: [] }] }, "이 모델에는 추론 수준이 없습니다."],
  ["권한", { permissions: [] }, "이 대화에서는 권한을 바꿀 수 없습니다. 도구 설정대로 실행합니다."],
  ["권한", { permissions: [PERMISSIONS[1]!], reported: uses("all") }, "묻지 않고 씁니다"],
])("nothing_to_choose_says_why: %s", async (key, state, why) => {
  await mount(state);
  expect(button(key)).not.toBeDisabled();
  expect(button(key)).toHaveAttribute("aria-description", why);
  expect(button(key).querySelector(".lucide-lock")).toBeInTheDocument();
  open(key);
  expect(screen.getByRole("menu", { name: key })).toHaveAccessibleDescription(why);
  expect(screen.queryByRole("menuitemradio")).toBeNull();
});

test("a_closed_conversation_only_shows", async () => {
  const state = { chosen: { model: "b" }, carried: { model: "a" }, reported: { model: "a", ...uses("ask") } };
  await mount(state, { state: "closed" });
  expect(head()).toHaveTextContent("모델: A추론: 도구 설정대로권한: 실행 전에 묻기");
  expect(within(head()).queryByRole("button")).toBeNull();
  expect(screen.getByRole("button", { name: "대화 목차" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "진행 계획" })).toBeEnabled();

  cleanup();
  await mount({ ...state, process: "unknown" });
  expect(head()).toHaveTextContent("모델: 지금 A · 다음 지시부터 B");
  // A shell in the folder can still be opened.
  expect(within(head()).queryByRole("button")).toBeNull();
});

test("a rejected first opening needs a new task and dismisses the earlier setting picker", async () => {
  const chat = await mount({ process: "off" }, { state: "failed" });
  open("권한");
  expect(screen.getByRole("menu", { name: "권한" })).toBeInTheDocument();
  chat.become({ head: 2, process: "off", needsNewTask: true, chosen: { model: "b" } });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(within(head()).queryAllByRole("button")).toHaveLength(0);
  expect(head()).not.toHaveTextContent("다음 지시부터");
  expect(chat.sent()).toHaveLength(0);
});

test("a rejected first opening cancels an open permission confirmation", async () => {
  const chat = await mount({ reported: uses("ask") });
  await pick("권한", "모두 허용");
  await chat.asked(1);
  await chat.refuse("agents.setting_widens");
  expect(dialog("권한을 넓힐까요?")).toBeInTheDocument();
  chat.become({ head: 2, process: "off", needsNewTask: true, reported: uses("ask") });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(head()).toHaveTextContent("권한: 실행 전에 묻기");
  expect(within(head()).queryByRole("button")).toBeNull();
  expect(chat.sent()).toHaveLength(1);
});

test.each([false, true])("a rejected opening hides a setting refusal, late answer %s", async (late) => {
  const chat = await mount();
  await pick("모델", "B");
  await chat.asked(1);
  if (!late) {
    await chat.refuse("agents.settings_changed", { version: 4 });
    expect(screen.getByRole("alert")).toHaveTextContent("그 사이 설정이 바뀌었습니다");
  }
  chat.become({ head: 2, process: "unknown", needsNewTask: true });
  if (late) await chat.refuse("agents.settings_changed", { version: 4 });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(chat.sent()).toHaveLength(1);
});

test("a late effort reset cannot undo a rejected opening or send the model change", async () => {
  const chat = await mount({ chosen: { effort: "high" } });
  await pick("모델", "느린 모델 추론은 도구 설정대로");
  await chat.asked(1);
  expect(chat.sent()[0]).toEqual(chat.set("effort", null));
  chat.become({ head: 2, process: "off", needsNewTask: true });
  await chat.answer({ head: 2, process: "off", settingsVersion: 4 });
  expect(chat.feed.conversation()?.needsNewTask).toBe(true);
  expect(within(head()).queryByRole("button")).toBeNull();
  expect(chat.sent()).toHaveLength(1);
});

test("a failed conversation and one that is off can be given other settings", async () => {
  const chat = await mount(
    { process: "off", failure: { type: "open", why: { type: "otherSettings" } } },
    { state: "failed" },
  );
  await pick("모델", "B");
  await chat.asked(1);
  await chat.answer({ process: "off", chosen: { model: "b" } });
  expect(text("모델")).toBe("모델: 확인 전 · 다음 지시부터 B");
});

test("a tool that uses another value than the chosen one is told under the settings", async () => {
  const chosen = { model: "b" };
  const chat = await mount({ chosen, carried: chosen, reported: { model: "a" } });
  expect(text("모델")).toBe("모델: A");
  expect(head()).toHaveTextContent("고른 값은 B인데 도구가 A를 쓰고 있습니다.");
  chat.become({ chosen, carried: chosen, reported: { model: "b" } });
  expect(head()).not.toHaveTextContent("고른 값은");
});

test("text_that_arrives_draws_no_header", async () => {
  const chat = await mount();
  act(() => void chat.feed.retain());
  const { asked, reply, notice, state } = wired(chat.wire);
  await asked(1);
  await reply(timelinePage([openRow(1, "", 0)], 1));
  await state(chat.feed.conversation());
  // Drawn, a setting is looked up.
  const drawn = vi.mocked(views.settingView);
  drawn.mockClear();
  // The clock stands still, and pieces wait for a while after a key.
  await later(10_000);
  for (let part = 1; part <= 10; part++) {
    await act(async () => notice(1, [{ position: 1, part, text: "글" }], 0, chat.task.id));
    await nextFrame();
  }
  expect(chat.feed.row(1)!.body).toMatchObject({ text: "글".repeat(10) });
  expect(drawn).not.toHaveBeenCalled();
});

test("one_change_at_a_time", async () => {
  const chat = await mount({ reported: { model: "a" } });
  await pick("모델", "B");
  await chat.asked(1);
  for (const key of ["모델", "추론", "권한"]) {
    expect(button(key)).toHaveAttribute("aria-disabled", "true");
    open(key);
    fireEvent.pointerDown(button(key), { button: 0 });
    expect(screen.queryByRole("menu")).toBeNull();
  }
  // The shortcuts of the app still work there.
  expect(fireEvent.keyDown(button("모델"), { key: "X", ctrlKey: true, shiftKey: true })).toBe(true);
  // It keeps the focus while it waits.
  expect(button("모델")).toHaveFocus();
  expect(chat.sent()).toHaveLength(1);
  await chat.answer({ reported: { model: "a" }, chosen: { model: "b" }, settingsVersion: 4 });
  await pick("추론", "높음 high");
  await chat.asked(2);
  expect(chat.sent()[1]).toEqual(chat.set("effort", "high", 4));
});

test("without a connection nothing can be chosen, and one that was lost is said", async () => {
  const chat = await mount();
  await pick("모델", "B");
  await chat.asked(1);
  await act(async () => chat.wire.close());
  await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("연결이 끊겨"));
  expect(button("모델")).toHaveAttribute("aria-disabled", "true");
  await act(async () => chat.wire.connect());
  await waitFor(() => expect(button("모델")).not.toHaveAttribute("aria-disabled"));
  // Not sent again by itself.
  expect(chat.sent()).toHaveLength(1);
});

test("a_child_names_the_conversation_that_gave_it", async () => {
  const parent = { id: "p", title: "설계", closed: false };
  const open = vi.spyOn(tabs, "openTarget");
  const chat = await mount({ delegatedBy: parent });
  expect(screen.getByText("맡긴 대화: 설계")).toBeInTheDocument();
  await press("열기");
  expect(open).toHaveBeenCalledWith({ kind: "agent", id: "p" }, { place: "preview" });
  chat.become({ delegatedBy: { ...parent, closed: true } });
  expect(screen.getByText("맡긴 대화: 설계 (끝냄)")).toBeInTheDocument();
  chat.become({ delegatedBy: null });
  expect(screen.queryByText(/맡긴 대화:/)).toBeNull();
});

test("the settings line marks only the edges with more to read", async () => {
  await mount();
  const line = head().parentElement!;
  Object.defineProperties(line, { clientWidth: { value: 300 }, scrollWidth: { value: 600 } });
  fireEvent.scroll(line);
  expect(line).toHaveAttribute("data-more-right");
  expect(line).not.toHaveAttribute("data-more-left");
  line.scrollLeft = 300;
  fireEvent.scroll(line);
  expect(line).not.toHaveAttribute("data-more-right");
  expect(line).toHaveAttribute("data-more-left");
});

test("unavailable chat actions stay out of the setting line until the tool opens", async () => {
  const features = { steer: false, compact: true, slashText: false, work: false, images: false };
  const state = { features, folderSettings: "notAsked" as const };
  const chat = await mount({ ...state, process: "starting" });
  for (const name of ["폴더 설정 다시 확인", "문맥 압축"]) expect(screen.queryByRole("button", { name })).toBeNull();
  chat.become({ ...state, head: 2, process: "on", turn });
  for (const name of ["폴더 설정 다시 확인", "문맥 압축"]) expect(screen.queryByRole("button", { name })).toBeNull();
  chat.become({ ...state, head: 3, process: "on" });
  for (const name of ["폴더 설정 다시 확인", "문맥 압축"]) expect(screen.getByRole("button", { name })).toBeEnabled();
});
