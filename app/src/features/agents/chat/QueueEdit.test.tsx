import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import type { ChatContent, ChatQueue, QueueChange, QueuedInstruction } from "../../../rpc/gen/rpc";
import { PaneContext } from "../../../workbench/pane";
import { usePreferences } from "../../settings/preferences";
import { composingDrafts, useDrafts, useSending } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { contentOf } from "./content";
import { useQueueEdits } from "./queueEditing";
import { forgetWindow, returning, returns } from "./submission";
import { mountTab } from "./test-tab";
import { boxText, sentRow, sizedList, timelinePage, typeText } from "./testing";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, stamps: {}, alternatives: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useQueueEdits.setState({ edits: {} });
  usePreferences.setState({ enterSends: false });
});
afterEach(cleanup);

const text = (value: string): ChatContent => ({ type: "text", text: value });
const row = (id: string, over: Partial<QueuedInstruction> = {}): QueuedInstruction => ({
  id,
  content: text(`${id}의 글`),
  state: "queued",
  reason: null,
  version: 3,
  atMs: 1,
  ...over,
});
const queue = (items: QueuedInstruction[], paused: ChatQueue["paused"] = "user") => ({
  queue: { paused, direct: null, items },
});

const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "예약한 지시" });
const noField = () => expect(screen.queryByRole("textbox", { name: "예약한 지시" })).not.toBeInTheDocument();
const composer = () => screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
const write = (value: string) => fireEvent.change(field(), { target: { value } });
const inList = () => within(screen.getByRole("list", { name: "전송 예약" }));
const rowOf = (words: string) => inList().getByText(words).closest<HTMLElement>("[data-instruction]")!;
const press = (name: string, at: HTMLElement = screen.getByRole("list", { name: "전송 예약" })) =>
  fireEvent.click(within(at).getByRole("button", { name }));
const edited = () => within(field().closest<HTMLElement>("[data-instruction]")!);
/** The buttons of the instruction that is being edited. */
const offered = () =>
  edited()
    .queryAllByRole("button")
    .map((button) => button.textContent);

/** The tab with `items` reserved, and the first of them being edited. */
async function editing(items = [row("i"), row("j")], first = "i의 글") {
  const wire = await mountTab(queue(items));
  press("고치기", rowOf(first));
  const changes = () => wire.requests("agents.queue").map(({ params }) => (params as { change: QueueChange }).change);
  return Object.assign(wire, {
    changes,
    list: (now: QueuedInstruction[], paused?: ChatQueue["paused"]) => wire.become(queue(now, paused)),
    asked: (count: number) => waitFor(() => expect(changes()).toHaveLength(count)),
    /** The daemon took the change, and tells the list as it is after it. */
    async took(now: QueuedInstruction[]) {
      await act(async () => wire.reply("agents.queue", queue(now).queue));
      await wire.become(queue(now));
    },
    refuse: (code: string) =>
      act(async () => wire.deliver({ type: "response", id: wire.request("agents.queue", -1).id, error: { code } })),
    /** The answer to the next read of the state. */
    async told(count: number, now: QueuedInstruction[]) {
      await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(count));
      await act(async () => wire.reply("agents.conversation", conversation("c", { head: 50, ...queue(now) })));
    },
    /** The rows that came since are read. */
    async read(...instructions: [position: number, instruction: string][]) {
      const before = wire.requests("agents.timeline").length;
      expect(before).toBeGreaterThan(1);
      const items = instructions.map(([position, instruction]) => sentRow(position, instruction));
      await act(async () => wire.reply("agents.timeline", timelinePage(items, 9)));
    },
  });
}

test("an image-only conflict shows the other selection before replacing it", async () => {
  const wire = await editing([row("i", { content: { type: "text", text: "i의 글", images: ["ours"] } })]);
  await wire.list([row("i", { version: 4, content: { type: "text", text: "i의 글", images: ["theirs"] } })]);
  expect(edited().getByText(/다른 창에서 고쳤습니다/)).toBeInTheDocument();
  const box = field().closest("[data-instruction]")!;
  expect(box.querySelector('[data-image="theirs"]')).toBeInTheDocument();
  expect(box.querySelector('[data-image="ours"]')).toBeInTheDocument();
});

test("a save before the storage event cannot restore a picture removed in another window", async () => {
  const wire = await editing([row("i", { content: { type: "text", text: "i의 글", images: ["a", "b"] } })]);
  const key = "devbox.agentDrafts";
  const saved = JSON.parse(localStorage.getItem(key)!);
  saved.state.edits.c.images = ["b"];
  localStorage.setItem(key, JSON.stringify(saved));
  write("새 글");
  await act(async () => void press("저장"));
  expect(wire.changes()).toEqual([]);
  expect(edited().queryAllByText("빼기")).toHaveLength(1);
  press("저장");
  await wire.asked(1);
  expect(wire.changes()[0]).toMatchObject({ content: { text: "새 글", images: ["b"] } });
});

test("an edit keeps the pictures unless the user removes them", async () => {
  const content: ChatContent = { type: "text", text: "i의 글", images: ["a", "b"] };
  const wire = await editing([row("i", { content })]);
  write("새 글");
  expect(contentOf(useQueueEdits.getState().edits.c!)).toEqual({ ...content, text: "새 글" });
  fireEvent.click(edited().getAllByText("빼기")[0]!);
  press("저장");
  await wire.asked(1);
  expect(wire.changes()[0]).toMatchObject({ content: { type: "text", text: "새 글", images: ["b"] } });
});

test("[저장] sends the text once and a late edit reply keeps another window's new recovery copy", async () => {
  const chat = await editing();
  expect(field()).toHaveValue("i의 글");
  expect(field()).toHaveFocus();
  expect(field().selectionStart).toBe(4);
  expect(offered()).toEqual(["저장", "취소"]);
  expect(edited().getByText("Enter 줄바꿈, Ctrl+Enter 저장")).toBeInTheDocument();
  // Nothing written yet: another one can be edited instead. After that it cannot.
  press("고치기", rowOf("j의 글"));
  expect(field()).toHaveValue("j의 글");
  press("고치기", rowOf("i의 글"));
  write("i의 새 글");
  press("고치기", rowOf("j의 글"));
  expect(field()).toHaveValue("i의 새 글");
  press("저장");
  press("저장하는 중…");
  await chat.asked(1);
  expect(chat.request("agents.queue").params).toEqual({
    id: "c",
    generation: 1,
    change: { type: "edit", instruction: "i", version: 3, content: text("i의 새 글") },
  });
  expect(returning("c", "i", "i의 새 글", undefined, undefined, "popout")).toBe(true);
  await chat.took([row("i", { content: text("i의 새 글"), version: 4 }), row("j")]);
  expect(returns("c")).toMatchObject([{ instruction: "i", text: "i의 새 글" }]);
  noField();
  await waitFor(() => expect(rowOf("i의 새 글")).toHaveFocus());
  expect(chat.changes()).toHaveLength(1);
});

test("a stopped queue needs no warning, one that goes on tells what goes out", async () => {
  const warning = "차례가 오면 고치기 전의 글이 나갑니다. 오래 고치려면 먼저 [예약 멈추기]를 누르세요.";
  const chat = await editing();
  expect(screen.queryByText(warning)).not.toBeInTheDocument();
  await chat.list([row("i"), row("j")], null);
  expect(screen.getByText(warning)).toBeInTheDocument();
});

test("[취소] and Esc: only the first gives the text up", async () => {
  await editing();
  write("버릴 글");
  fireEvent.keyDown(field(), { key: "Escape" });
  expect(field()).toHaveValue("버릴 글");
  press("취소");
  noField();
  expect(useDrafts.getState().text.c ?? "").toBe("");
  await waitFor(() => expect(rowOf("i의 글")).toHaveFocus());
});

test("the_send_key_saves", async () => {
  const chat = await editing();
  write("한");
  fireEvent.compositionStart(field());
  fireEvent.keyDown(field(), { key: "Enter", keyCode: 229, isComposing: true });
  fireEvent.compositionEnd(field());
  fireEvent.keyUp(field(), { key: "Enter" });
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  fireEvent.keyDown(field(), { key: "Enter" });
  fireEvent.keyUp(field(), { key: "Enter" });
  expect(chat.changes()).toEqual([]);
  fireEvent.keyDown(field(), { key: "Enter", ctrlKey: true });
  fireEvent.keyDown(field(), { key: "Enter", ctrlKey: true, repeat: true });
  fireEvent.keyUp(field(), { key: "Enter", ctrlKey: true });
  await chat.asked(1);
  await chat.took([row("i", { content: text("한"), version: 4 }), row("j")]);
  noField();

  act(() => usePreferences.setState({ enterSends: true }));
  press("고치기", rowOf("j의 글"));
  expect(edited().getByText("Shift+Enter 줄바꿈, Enter 저장")).toBeInTheDocument();
  write("한글");
  fireEvent.compositionStart(field());
  fireEvent.keyDown(field(), { key: "Enter", keyCode: 229, isComposing: true });
  fireEvent.compositionEnd(field());
  fireEvent.keyUp(field(), { key: "Enter" });
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  expect(chat.changes()).toHaveLength(1);
  fireEvent.keyDown(field(), { key: "Enter" });
  await chat.asked(2);
  expect(chat.changes()[1]).toEqual({ type: "edit", instruction: "j", version: 3, content: text("한글") });
});

test("an_edited_command_stays_a_command", async () => {
  const content: ChatContent = { type: "command", name: "review", args: "a" };
  const chat = await editing([row("i", { content })], "/review a");
  const line = "명령으로 보냅니다: /review";
  expect(field()).toHaveValue("/review a");
  expect(edited().getByText(line)).toBeInTheDocument();
  write("리뷰 a");
  expect(edited().queryByText(line)).not.toBeInTheDocument();
  press("저장");
  await chat.asked(1);
  expect(chat.changes()[0]).toMatchObject({ content: text("리뷰 a") });
  await chat.refuse("agents.input_too_large");
  write("/review a b");
  expect(edited().getByText(line)).toBeInTheDocument();
  press("저장");
  await chat.asked(2);
  expect(chat.changes()[1]).toMatchObject({ content: { type: "command", name: "review", args: "a b" } });
});

test("while a save is on its way no other one is edited, and afterwards each of them can be", async () => {
  const chat = await editing();
  const states = chat.requests("agents.conversation").length;
  // Nothing was written, so only the save itself holds the others back.
  press("저장");
  await chat.asked(1);
  press("고치기", rowOf("j의 글"));
  expect(field()).toHaveValue("i의 글");
  const after = [row("i", { version: 4 }), row("j")];
  await act(async () => chat.reply("agents.queue", queue(after).queue));
  await chat.told(states + 1, after);
  noField();
  for (const each of ["j의 글", "i의 글"]) {
    press("고치기", rowOf(each));
    expect(field()).toHaveValue(each);
    expect(offered()).toEqual(["저장", "취소"]);
  }
});

test("a refused save says why, and keeps the box and its text", async () => {
  const chat = await editing();
  write("/이건 뭐지");
  press("저장");
  await chat.asked(1);
  await chat.refuse("agents.text_may_be_command");
  expect(edited().getByRole("alert")).toHaveTextContent("/로 시작하는 글은 도구가 명령으로 실행할 수 있어");
  expect(field()).toHaveValue("/이건 뭐지");
  expect(offered()).toEqual(["저장", "취소"]);
  write("  ");
  press("저장");
  await act(async () => {});
  expect(chat.changes()).toHaveLength(1);
});

const SENDING = "지금 이 지시를 보내는 중이라 고칠 수 없습니다. 고친 글은 여기에 있습니다.";
const SENT = "그 사이 이 지시를 보냈습니다. 고친 글은 여기에 있습니다.";
const REMOVED = "다른 창에서 이 예약을 지웠습니다. 고친 글은 여기에 있습니다.";
const CHECKING = "예약이 어떻게 되었는지 확인하는 중…";
const MOVE = ["초안으로 옮기기", "취소"];

test("a_save_too_late_keeps_the_text", async () => {
  const chat = await editing();
  write("늦은 글");
  const states = chat.requests("agents.conversation").length;
  press("저장");
  await chat.asked(1);
  await chat.refuse("agents.instruction_changed");
  await chat.told(states + 1, [row("i", { state: "sending", version: 4 }), row("j")]);
  expect(edited().getByText(SENDING)).toBeInTheDocument();
  expect(offered()).toEqual(MOVE);
  expect(field()).toHaveValue("늦은 글");
  // The daemon's own words are about no instruction in particular.
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(chat.changes()).toHaveLength(1);
  // The key does what [저장] did, and that is no longer there.
  fireEvent.keyDown(field(), { key: "Enter", ctrlKey: true });
  await act(async () => {});
  expect(chat.changes()).toHaveLength(1);
});

test.each(["sending", "unknown"] as const)("a box in which nothing was written closes with %s", async (state) => {
  const chat = await editing();
  await chat.list([row("i", { state, version: 4 }), row("j")]);
  noField();
  expect(screen.queryByRole("button", { name: "초안으로 옮기기" })).not.toBeInTheDocument();
  await waitFor(() => expect(rowOf("i의 글")).toHaveFocus());
  expect(useDrafts.getState().text.c ?? "").toBe("");
});

test("a save that came too late for one that is reserved again says so", async () => {
  const chat = await editing();
  write("새 글");
  const states = chat.requests("agents.conversation").length;
  press("저장");
  await chat.asked(1);
  await chat.refuse("agents.instruction_changed");
  await chat.told(states + 1, [row("i", { version: 5 }), row("j")]);
  expect(edited().getByText("다른 창에서 고쳤습니다: i의 글")).toBeVisible();
  fireEvent.keyDown(field(), { key: "Enter", ctrlKey: true });
  expect(chat.changes()).toHaveLength(1);
  press("이 글로 바꾸기");
  await chat.asked(2);
  expect(chat.changes()[1]).toMatchObject({ version: 5, content: text("새 글") });
});

test("another_window_saved_first", async () => {
  const chat = await editing();
  write("내 글");
  await chat.list([row("i", { content: text("남의 글"), version: 4 }), row("j")]);
  expect(edited().getByText("다른 창에서 고쳤습니다: 남의 글")).toBeInTheDocument();
  expect(offered()).toEqual(["이 글로 바꾸기", "취소"]);
  // A key pressed for [저장] does not write over a text that was just seen for the first time.
  fireEvent.keyDown(field(), { key: "Enter", ctrlKey: true });
  await act(async () => {});
  expect(chat.changes()).toEqual([]);
  const states = chat.requests("agents.conversation").length;
  press("이 글로 바꾸기");
  await chat.asked(1);
  expect(chat.changes()[0]).toMatchObject({ version: 4, content: text("내 글") });
  await chat.refuse("agents.instruction_changed");
  await chat.told(states + 1, [row("i", { content: text("또 남의 글"), version: 5 }), row("j")]);
  expect(edited().getByText("다른 창에서 고쳤습니다: 또 남의 글")).toBeInTheDocument();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(field()).toHaveValue("내 글");
  press("이 글로 바꾸기");
  await chat.asked(2);
  expect(chat.changes()[1]).toMatchObject({ version: 5 });
});

/** [저장], and the connection breaks before the answer. */
async function lostSave() {
  const chat = await editing();
  write("고친 글");
  press("저장");
  await chat.asked(1);
  const states = chat.requests("agents.conversation").length;
  await act(async () => chat.close());
  expect(edited().getByRole("alert")).toHaveTextContent("확인하지 못했습니다");
  await act(async () => chat.connect());
  return { chat, states };
}

test("a_save_whose_answer_is_lost_is_not_made_twice", async () => {
  const { chat, states } = await lostSave();
  await chat.told(states + 1, [row("i", { content: text("고친 글"), version: 4 }), row("j")]);
  noField();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(chat.changes()).toHaveLength(1);
  // Nothing of it is left for the next edit.
  press("고치기", rowOf("고친 글"));
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

test.each([["고친 글"], ["i의 글"]])("a lost save, and the instruction went out meanwhile as %s", async (went) => {
  const { chat, states } = await lostSave();
  await chat.told(states + 1, [row("j")]);
  const reads = chat.requests("agents.timeline").length;
  const user = sentRow(2, "i");
  await act(async () =>
    chat.reply(
      "agents.timeline",
      timelinePage([{ ...user, body: { ...user.body, text: went } as typeof user.body }], 9),
    ),
  );
  if (went === "고친 글") await waitFor(noField);
  else {
    expect(await edited().findByText(SENT)).toBeInTheDocument();
    expect(field()).toHaveValue("고친 글");
  }
  expect(reads).toBeGreaterThan(1);
  expect(chat.changes()).toHaveLength(1);
  expect(chat.requests("agents.submit")).toEqual([]);
});

test("a_removed_one_leaves_the_text", async () => {
  const chat = await editing();
  write("남을 글");
  await chat.list([row("j")]);
  expect(edited().getByText(CHECKING)).toBeInTheDocument();
  await chat.read();
  expect(await edited().findByText(REMOVED)).toBeInTheDocument();
  expect(field()).toHaveValue("남을 글");
  expect(offered()).toEqual(MOVE);
  // Where the row was: ahead of the one that was behind it.
  const ids = inList()
    .getAllByRole("listitem")
    .map((each) => each.dataset.instruction);
  expect(ids).toEqual(["i", "j"]);
});

test("what_is_not_read_yet_is_not_called_deleted", async () => {
  const chat = await editing();
  write("고친 글");
  await chat.list([row("j")]);
  expect(edited().getByText(CHECKING)).toBeInTheDocument();
  expect(edited().queryByText(/지웠습니다/)).not.toBeInTheDocument();
  expect(offered()).toEqual([]);
  // The text can be written on meanwhile.
  write("더 고친 글");
  await chat.read([2, "i"]);
  expect(await edited().findByText(SENT)).toBeInTheDocument();
  expect(field()).toHaveValue("더 고친 글");
  expect(offered()).toEqual(MOVE);
});

test("one that may have been sent is not said to be deleted", async () => {
  await editing();
  // As after the conversation was let go and read anew: nobody saw this one in the queue.
  act(() => useQueueEdits.getState().set("c", { instruction: "x", original: "x의 글", text: "고친 글" }));
  expect(
    edited().getByText(
      "이 예약이 목록에 없습니다. 이미 보냈을 수 있으니 대화에서 확인하세요. 고친 글은 여기에 있습니다.",
    ),
  ).toBeInTheDocument();
  expect(offered()).toEqual(MOVE);
});

test("an instruction that is not confirmed keeps the edit apart", async () => {
  const chat = await editing([row("j"), row("i")]);
  write("고친 글");
  await chat.list([row("j"), row("i", { state: "unknown", version: 5 })], "unknown");
  expect(
    edited().getByText("이 지시를 보냈지만 전달을 확인하지 못했습니다. 고친 글은 여기에 있습니다."),
  ).toBeInTheDocument();
  expect(offered()).toEqual(MOVE);
  // The box moves on screen, and the text box is the same one: a composition in it goes on.
  expect(field()).toHaveFocus();
  press("초안으로 옮기기");
  expect(useDrafts.getState().text.c).toBe("고친 글");
  expect(within(rowOf("i의 글")).getByRole("button", { name: "전달됨으로 표시" })).toBeInTheDocument();
});

test("a_text_moved_to_the_draft_is_there_once", async () => {
  useDrafts.getState().set("c", "쓰던 글");
  const chat = await editing();
  write("고친 글");
  await chat.list([row("i", { state: "sending", version: 4 }), row("j")]);
  const button = edited().getByRole("button", { name: "초안으로 옮기기" });
  fireEvent.click(button);
  fireEvent.click(button);
  noField();
  expect(boxText()).toBe("쓰던 글\n\n고친 글");
  await waitFor(() => expect(composer()).toHaveFocus());
  await chat.list([row("j")]);
  await chat.read([2, "i"]);
  expect(boxText()).toBe("쓰던 글\n\n고친 글");
  expect(chat.changes()).toEqual([]);
});

test("an edited command moved into an empty draft is still one", async () => {
  const content: ChatContent = { type: "command", name: "review", args: "a" };
  const chat = await editing([row("i", { content })], "/review a");
  write("/review a b");
  await chat.list([row("i", { content, state: "sending", version: 4 })]);
  press("초안으로 옮기기");
  const { text: drafts, marks } = useDrafts.getState();
  expect(contentOf({ text: drafts.c!, command: marks.c?.name })).toEqual({
    type: "command",
    name: "review",
    args: "a b",
  });
});

test.each(["in a pane", "in a window of its own"])("switching_tasks_keeps_the_edit, %s", async (where) => {
  const chat = await editing();
  write("고치던 글");
  const pane = { id: 7, active: true, holdsFocus: () => false };
  const show = (id: string) => {
    const tab = <ChatTab task={chatTask(id)} />;
    chat.show(where === "in a pane" ? <PaneContext.Provider value={pane}>{tab}</PaneContext.Provider> : tab);
  };
  await act(async () => show("d"));
  noField();
  expect(useDrafts.getState().text.d ?? "").toBe("");
  await act(async () => show("c"));
  expect(field()).toHaveValue("고치던 글");
  // It came back by itself: nobody pressed [고치기] now.
  expect(field()).not.toHaveFocus();
  expect(offered()).toEqual(["저장", "취소"]);
});

test("the box says while a syllable is being composed in it, also when it goes away in between", async () => {
  await editing();
  const composing = () => [...composingDrafts];
  fireEvent.compositionStart(field());
  expect(composing()).toEqual(["c/i"]);
  fireEvent.compositionEnd(field());
  expect(composing()).toEqual([]);
  fireEvent.compositionStart(field());
  press("취소");
  noField();
  expect(composing()).toEqual([]);
});

/** What a window that is loaded again reads. */
const loaded = async () => {
  vi.resetModules();
  return (await import("./queueEditing")).useQueueEdits.getState().edits;
};

test("trying the next row offers to go to the unfinished edit", async () => {
  const content: ChatContent = { type: "text", text: "i의 글", images: ["a", "b"] };
  const items = [row("i", { content }), row("j")];
  await editing(items);
  write("고치던 글");
  fireEvent.click(edited().getAllByText("빼기")[0]!);
  cleanup();
  useQueueEdits.setState({ edits: {} });
  await mountTab(queue(items));
  press("고치기", rowOf("j의 글"));
  expect(screen.getByText(/고치던 지시를 먼저 저장하거나 취소하세요/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "고치던 지시로 이동" }));
  expect(field()).toHaveFocus();
  expect(field()).toHaveValue("고치던 글");
  expect(edited().getAllByText("빼기")).toHaveLength(1);
  press("취소");
  press("고치기", rowOf("j의 글"));
  expect(field()).toHaveValue("j의 글");
});

test("a_half_edited_instruction_is_there_after_a_reload", async () => {
  await editing();
  write("반쯤 고친 글");
  const kept = await loaded();
  expect(kept.c).toMatchObject({ instruction: "i", text: "반쯤 고친 글" });
  // The page is gone, and with it all that it held.
  cleanup();
  useQueueEdits.setState({ edits: kept });
  await mountTab(queue([row("i"), row("j")]));
  expect(field()).toHaveValue("반쯤 고친 글");
  // Nobody pressed [고치기] in this window.
  expect(field()).not.toHaveFocus();
  expect(offered()).toEqual(["저장", "취소"]);
});

test.each<[string, (chat: Awaited<ReturnType<typeof editing>>) => Promise<unknown>]>([
  ["is saved", (chat) => chat.list([row("i", { content: text("고친 글"), version: 4 }), row("j")])],
  ["is cancelled", async () => press("취소")],
  [
    "went out and its text is moved to the draft",
    async (chat) => {
      await chat.list([row("i", { state: "sending", version: 4 }), row("j")]);
      press("초안으로 옮기기");
    },
  ],
])("nothing of an edit is kept once it %s", async (_, end) => {
  const chat = await editing();
  write("고친 글");
  await end(chat);
  noField();
  expect(await loaded()).toEqual({});
});

test("an_edit_does_not_take_the_focus_back", async () => {
  const chat = await editing();
  write("고친 글");
  act(() => composer().focus());
  typeText("다른 지시");
  await chat.list([row("j")]);
  await chat.read([2, "i"]);
  expect(await edited().findByText(SENT)).toBeInTheDocument();
  expect(composer()).toHaveFocus();
  press("취소");
  await act(async () => {});
  expect(composer()).toHaveFocus();
});

test("both versions of a simultaneous edit can be read and checked separately", async () => {
  const chat = await editing();
  const name = "devbox.agentDrafts";
  const prior = JSON.parse(localStorage.getItem(name)!);
  prior.state.edits.c.text = "다른 창의 글";
  localStorage.setItem(name, JSON.stringify(prior));
  // No storage event has reached this editor yet.
  write("여기서 고친 글");
  expect(field()).toHaveValue("여기서 고친 글");
  fireEvent.click(screen.getByText(/다른 창에서 고친 글도 보관/));
  expect(screen.getByText("다른 창의 글")).toBeVisible();
  await act(async () => void press("다른 편집본 열기"));
  expect(field()).toHaveValue("다른 창의 글");
  expect(screen.getByText("여기서 고친 글")).toBeVisible();
  expect(chat.changes()).toHaveLength(0);
});

test("a local edit stays open without a save RPC when its storage is full", async () => {
  const chat = await editing();
  const writeStorage = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === "devbox.agentDrafts") throw new Error("quota");
    writeStorage.call(this, key, value);
  });
  write("여기서 고친 글");
  press("저장");
  expect(await screen.findByRole("alert")).toHaveTextContent("저장하지 못했습니다");
  expect(field()).toHaveValue("여기서 고친 글");
  expect(chat.changes()).toHaveLength(0);
});
