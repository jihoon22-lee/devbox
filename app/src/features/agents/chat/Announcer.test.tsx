import { act, cleanup, fireEvent, render } from "@testing-library/react";
import type { ChatConversation, ChatItemBody, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { Announcer } from "./Announcer";
import { feedOf } from "./feed";
import { conversation, nextFrame, requestRow, row, timelinePage, wired } from "./testing";
import { useFeed } from "./useFeed";

let visibility: DocumentVisibilityState;
beforeEach(() => {
  visibility = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const turn = (id: string) => ({ id, by: "user" as const, startedMs: 1 });
const running = (id: string) => ({ turn: turn(id) });
const answer = (text: string, questions: unknown[] = []) => ({ kind: "answer", text, questions }) as ChatItemBody;
const said = (position: number, of: string, text: string, over: Partial<TimelineItem> = {}) =>
  row(position, answer(text), { turn: of, ...over });
const notice = (position: number, of: string, code: "turnStopped" | "turnFailed", text = "") =>
  row(position, { kind: "notice", level: "warning", code, text }, { turn: of });

/** Lets what was answered come through. A clock that stands still also stops `waitFor`. */
const settle = () => act(async () => {});
const pass = (ms: number) => act(async () => void vi.advanceTimersByTime(ms));

/** The box in the conversation `a`, which is in `state` and holds `rows`. */
async function mount(state: Partial<ChatConversation>, rows: TimelineItem[], newer = false) {
  const wire = new ProjectWire();
  const chat = wired(wire);
  function Box() {
    return <Announcer feed={useFeed("a")} title="작업" />;
  }
  const view = render(
    <RpcProvider client={wire.client}>
      <Box />
    </RpcProvider>,
  );
  await settle();
  const box = view.container.querySelector("[aria-live]")!;
  // It is there before anything is known.
  expect(box).toBeEmptyDOMElement();
  const feed = feedOf(wire.client, "a");
  if (newer) vi.spyOn(feed, "edges").mockReturnValue({ older: true, newer: true });
  await chat.reply(timelinePage(rows, 1));
  await chat.state(conversation(state));
  let change = 1;
  let head = 1;
  return {
    ...chat,
    box,
    /** The reader goes far up: the end of the conversation is let go. */
    far: () => vi.spyOn(feed, "edges").mockReturnValue({ older: true, newer: true }),
    /** Changed rows, read after a notice. */
    async push(...items: TimelineItem[]) {
      await act(async () => chat.notice(++change));
      await chat.reply(timelinePage(items, change));
    },
    async piece(position: number, part: number, text: string) {
      await act(async () => chat.notice(change, [{ position, part, text }]));
      await nextFrame();
    },
    become: (next: Partial<ChatConversation>) => act(async () => feed.accept(conversation({ head: ++head, ...next }))),
    async show(shown: boolean) {
      visibility = shown ? "visible" : "hidden";
      await act(async () => void fireEvent(document, new Event("visibilitychange")));
    },
  };
}

test("a_finished_answer_is_told_once", async () => {
  const chat = await mount(running("t"), [said(1, "t", "**결", { open: true, part: 1 })]);
  const seen: string[] = [];
  const watch = new MutationObserver(() => void seen.push(chat.box.textContent ?? ""));
  watch.observe(chat.box, { childList: true, characterData: true, subtree: true });
  for (let part = 2; part < 22; part++) await chat.piece(1, part, "과");
  await pass(5000);
  expect(chat.box).toBeEmptyDOMElement();
  await chat.become({});
  await chat.push(said(1, "t", "**결과**입니다"));
  await pass(499);
  expect(chat.box).toBeEmptyDOMElement();
  await pass(1);
  expect(chat.box).toHaveTextContent(/^작업: 결과입니다$/);
  // What is saved of the turn after its end says nothing new.
  await chat.push(said(1, "t", "**결과**입니다."), said(2, "t", "더"));
  await chat.become({ tokens: null });
  await pass(5000);
  expect(chat.box).toHaveTextContent(/^작업: 결과입니다$/);
  expect(seen).toEqual(["작업: 결과입니다"]);
});

test("an answer with a question says that there is one", async () => {
  const chat = await mount(running("t"), [
    row(1, answer("고를까요?", [{ text: "무엇을", options: [] }]), { turn: "t" }),
  ]);
  await chat.become({});
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 고를까요\? 질문이 있습니다\.$/);
});

test("the_state_may_come_before_the_rows", async () => {
  const chat = await mount(running("t"), [said(1, "t", "결", { open: true, part: 1 })]);
  await chat.become({});
  await pass(1000);
  expect(chat.box).toBeEmptyDOMElement();
  await chat.push(said(1, "t", "결과"));
  expect(chat.box).toHaveTextContent(/^작업: 결과$/);
  // Nor is it waited for once the next turn runs.
  await chat.become(running("t2"));
  await chat.become({});
  await pass(1000);
  await chat.become(running("t3"));
  await chat.push(said(2, "t2", "늦은 답"));
  await pass(1000);
  expect(chat.box).toBeEmptyDOMElement();
});

test("the next turn may start with the end of the one before it", async () => {
  const chat = await mount(running("t"), [said(1, "t", "하나")]);
  await chat.become(running("t2"));
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 하나$/);
  // Its answer is the last one, still being written.
  await chat.push(said(2, "t2", "둘", { open: true, part: 1 }));
  await chat.become(running("t3"));
  expect(chat.box).toBeEmptyDOMElement();
  await pass(500);
  expect(chat.box).toBeEmptyDOMElement();
});

test("an answer is told also when the next one is being written by then", async () => {
  const chat = await mount(running("t"), [said(1, "t", "먼저"), said(2, "t", "하나")]);
  await chat.become(running("t2"));
  await chat.push(said(3, "t2", "둘", { open: true, part: 1 }));
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 하나$/);
});

test("a_failed_and_a_stopped_answer_say_so", async () => {
  const chat = await mount(running("t"), [said(1, "t", "반만", { open: true, part: 1 })]);
  await chat.push(said(1, "t", "반만"), notice(2, "t", "turnStopped"));
  await chat.become({});
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 답변을 중단했습니다$/);

  // [거절하고 중단]: the answer before the request was finished.
  await chat.become(running("t2"));
  await chat.push(said(3, "t2", "지우겠습니다"), { ...requestRow(4), turn: "t2" });
  await chat.push(
    { ...requestRow(4, { type: "answered", by: "refuse" } as never), turn: "t2" },
    notice(5, "t2", "turnStopped"),
  );
  await chat.become({});
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 답변을 중단했습니다$/);

  await chat.become(running("t3"));
  await chat.push(said(6, "t3", "반만"), notice(7, "t3", "turnFailed", "한도"));
  await chat.become({});
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 답변을 끝내지 못했습니다: 한도$/);
});

test("far from the end only the end itself is told, and a command says nothing", async () => {
  const far = await mount(running("t"), [said(1, "t", "먼저 쓴 답")], true);
  await far.become({});
  await pass(500);
  expect(far.box).toHaveTextContent(/^작업: 답변이 끝났습니다$/);
  cleanup();
  vi.restoreAllMocks();
  const command = await mount(running("t"), [said(1, "before", "앞의 답")]);
  await command.become({});
  await pass(5000);
  expect(command.box).toBeEmptyDOMElement();
});

test("a quiet end is not told later, when the reader goes far up", async () => {
  const chat = await mount(running("t"), [said(1, "before", "앞의 답")]);
  await chat.become({});
  await pass(500);
  expect(chat.box).toBeEmptyDOMElement();
  chat.far();
  await chat.push(said(2, "before", "더"));
  await pass(5000);
  expect(chat.box).toBeEmptyDOMElement();
});

test("nothing_is_told_on_opening", async () => {
  const chat = await mount({}, [said(1, "t", "끝난 답")]);
  await pass(5000);
  expect(chat.box).toBeEmptyDOMElement();

  await chat.become(running("t2"));
  await chat.push(said(2, "t2", "쓰는 중", { open: true, part: 1 }));
  await chat.show(false);
  await pass(5000);
  await chat.show(true);
  // Until its state was read again the conversation is as it was left.
  await chat.reply(timelinePage([said(2, "t2", "숨은 동안 끝난 답")], 9));
  await chat.state(conversation({ head: 9 }));
  await pass(5000);
  expect(chat.box).toBeEmptyDOMElement();
});

test("what ended just before the window was hidden is not told on return", async () => {
  const chat = await mount(running("t"), [said(1, "t", "결과")]);
  await chat.become({});
  await pass(200);
  await chat.show(false);
  await pass(5000);
  await chat.show(true);
  await chat.state(conversation({ head: 9 }));
  await pass(5000);
  expect(chat.box).toBeEmptyDOMElement();
});

test("the_same_words_are_told_again", async () => {
  const chat = await mount(running("t"), [said(1, "t", "고쳤습니다.")]);
  await chat.become({});
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 고쳤습니다\.$/);
  await chat.become(running("t2"));
  expect(chat.box).toBeEmptyDOMElement();
  await chat.push(said(2, "t2", "고쳤습니다."));
  await chat.become({});
  await pass(500);
  expect(chat.box).toHaveTextContent(/^작업: 고쳤습니다\.$/);
});
