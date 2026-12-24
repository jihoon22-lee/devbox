import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ItemStatus, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { chatTask } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";
import { openedOf } from "./opened";
import { fakeLayout } from "./test-layout";
import {
  answerRow,
  answerRows,
  conversation,
  frames,
  mountList,
  openRow,
  requestRow,
  row,
  sizedList,
  timelinePage,
} from "./testing";

const ROW = 100;
const VIEW = 600;
let sized: ReturnType<typeof sizedList>;
let visibility: DocumentVisibilityState;
beforeEach(() => {
  sized = sizedList({ width: 800, height: VIEW, row: ROW });
  visibility = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
  localStorage.clear();
  openedOf("a").clear();
});
afterEach(cleanup);

const page = timelinePage;
const code = `\`\`\`\n${"줄\n".repeat(41)}\`\`\``;
/** `scrollTop` at the end of `count` rows, all of them drawn before. */
const end = (count: number) => count * ROW - VIEW;
const button = (name: string) => screen.queryByRole("button", { name });
const article = (chat: { log(): HTMLElement }, position: number) =>
  chat.log().querySelector<HTMLElement>(`[data-row="${position}"]`)!;
const closed = (position: number) =>
  requestRow(position, { type: "answered", answer: { type: "choice", choice: "refuse" } });
/** A window that lacks the end: the rows around one far above are read. */
async function farAbove() {
  const chat = await mountList(page(answerRows(901, 1000), 1, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.list().jump(50, "row");
  });
  await chat.reply(page(answerRows(1, 100), 1));
  await frames(4);
  expect(await found).toBe(true);
  return chat;
}

test("loading, empty and a failed read with a way to read again", async () => {
  const chat = await mountList();
  expect(screen.getByText("대화를 불러오는 중…")).toBeInTheDocument();
  await act(async () => chat.wire.fail("agents.timeline"));
  await screen.findByRole("button", { name: "다시 확인" });
  expect(screen.queryByText("아직 주고받은 내용이 없습니다")).not.toBeInTheDocument();
  await act(async () => button("다시 확인")!.click());
  await chat.reply(page([], 0));
  expect(screen.getByText("아직 주고받은 내용이 없습니다")).toBeInTheDocument();
});

test("the list is one stop of the Tab key and is not read aloud piece by piece", async () => {
  const chat = await mountList(page([answerRow(1)], 1));
  expect(chat.log()).toHaveAttribute("aria-live", "off");
  expect(chat.log()).toHaveAttribute("tabindex", "0");
});

test("of a thousand rows only those near the screen are drawn", async () => {
  const chat = await mountList(page(answerRows(1, 300), 1));
  await chat.scrollTo(2000);
  await chat.push(...answerRows(301, 1000));
  expect(feedOf(chat.wire.client, "a").positions()).toHaveLength(1000);
  expect(screen.getAllByRole("article").length).toBeLessThanOrEqual(20);
  await chat.scrollTo(70_000);
  expect(chat.top()!.position).toBeGreaterThan(700);
  expect(screen.getAllByRole("article").length).toBeLessThanOrEqual(20);
});

test("the list follows the end, and does not move while the reader looks above", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  expect(chat.log().scrollTop).toBe(end(10));
  await chat.push(answerRow(11));
  expect(chat.log().scrollTop).toBe(end(11));
  // Many at once: what is on screen is drawn at once.
  await chat.push(...answerRows(12, 90));
  expect(chat.fromEnd()).toBe(0);
  expect(chat.drawn().at(-1)).toBe(90);
  await chat.scrollTo(250);
  expect(chat.following()).toBe(false);
  await chat.push(answerRow(91), answerRow(92));
  expect(chat.log().scrollTop).toBe(250);
  // Within 24px of the end is the end.
  await chat.scrollTo(chat.log().scrollTop + chat.fromEnd() - 20);
  await chat.push(answerRow(93));
  expect(chat.fromEnd()).toBe(0);
  expect(chat.drawn().at(-1)).toBe(93);
});

test("a row that grows leaves the list at its end", async () => {
  const chat = await mountList(page([...answerRows(1, 9), openRow(10, "a", 1)], 1));
  sized.tall.set(10, 350);
  await chat.piece(10, 2, "b");
  await sized.resized();
  expect(chat.log().scrollTop).toBe(end(10) + 250);
  // Without any event: a long text is drawn late.
  sized.tall.set(10, 5000);
  await sized.resized();
  expect(chat.log().scrollTop).toBe(end(10) + 4900);
});

test("a row that grows above the reader or under the line leaves the line where it is", async () => {
  const chat = await mountList(page(answerRows(1, 40), 1));
  await chat.scrollTo(2030);
  const at = chat.top()!;
  sized.tall.set(at.position - 3, 400);
  await sized.resized();
  expect(chat.top()).toEqual(at);
  sized.tall.set(at.position + 2, 400);
  await sized.resized();
  expect(chat.top()).toEqual(at);
  // Also on the way up, where the rows above get their heights as they come near.
  await chat.scrollTo(chat.log().scrollTop - 200);
  const up = chat.top()!;
  expect(up.position).toBeLessThan(at.position);
  sized.tall.set(up.position - 2, 40);
  await sized.resized();
  expect(chat.top()).toEqual(up);
});

test.each([false, true])(
  "a page upwards leaves the line that was on top on the screen (drawn before: %s)",
  async (drawn) => {
    const chat = await mountList(page(answerRows(1, 40), 1));
    for (const position of [28, 29, 30]) sized.tall.set(position, 390);
    const was = chat.top()!;
    expect(was.position).toBe(35);
    const to = chat.log().scrollTop - 500;
    if (drawn) {
      // A row that arrives is drawn after the browser scrolled and before it tells of it.
      fireEvent.wheel(chat.log(), { deltaY: -500 });
      chat.log().scrollTop = to;
      await chat.push(answerRow(41));
    }
    // The rows that come on screen are far higher than they were taken for.
    await chat.scrollTo(to);
    const { scrollTop } = chat.log();
    const start = (position: number) =>
      Number(/translateY\((.*)px\)/.exec(article(chat, position).parentElement!.style.transform)?.[1]);
    expect(start(was.position) + was.inside - scrollTop).toBe(500);
  },
);

test("a long answer that comes in from above and gets its real height moves nothing on screen", async () => {
  const chat = await mountList(page(answerRows(1, 40), 1));
  await chat.scrollTo(2030);
  const at = chat.top()!;
  // Its lower end is on screen now, and it was taken for shorter than it is.
  await chat.scrollTo(chat.log().scrollTop - at.inside - 40);
  const { position } = chat.top()!;
  expect(position).toBe(at.position - 1);
  const start = () =>
    Number(/translateY\((.*)px\)/.exec(article(chat, at.position).parentElement!.style.transform)?.[1]) -
    chat.log().scrollTop;
  const was = start();
  sized.tall.set(position, 700);
  await sized.resized();
  expect(start()).toBe(was);
});

test("pieces of a long answer above and under the line get their heights together", async () => {
  const text = Array.from({ length: 3000 }, (_, i) => `문단 ${i}`).join("\n\n");
  const long = row(10, { kind: "answer", text, questions: [] });
  const chat = await mountList(page([...answerRows(1, 9), long], 1));
  const pieces = article(chat, 10).querySelectorAll("[data-chunk]").length;
  expect(pieces).toBeGreaterThan(8);
  await chat.scrollTo(chat.log().scrollTop - chat.top()!.inside + 340);
  expect(chat.top()).toEqual({ position: 10, inside: 340 });
  sized.view.row = 130;
  await sized.resized();
  expect(chat.top()).toEqual({ position: 10, inside: 3 * 130 + 40 });
});

test("a pressed button stays where it is, also in a row that began above the screen", async () => {
  const long = row(10, { kind: "answer", text: code, questions: [] });
  const chat = await mountList(page([...answerRows(1, 9), long, ...answerRows(11, 30)], 1));
  sized.tall.set(10, 300);
  await chat.scrollTo(1000);
  await chat.scrollTo(chat.log().scrollTop - 200);
  expect(chat.top()!.position).toBe(10);
  const { scrollTop } = chat.log();
  sized.tall.set(10, 900);
  await act(async () => fireEvent.click(button("모두 보기 (41줄)")!));
  await sized.resized();
  await frames(3);
  expect(chat.log().scrollTop).toBe(scrollTop);
});

test("the end is followed when what stands under the list takes of its height", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  sized.view.height = 400;
  await sized.resized();
  expect(chat.log().scrollTop).toBe(10 * ROW - 400);
  // Again, before the event of the list's own move came.
  sized.view.height = 380;
  fireEvent.scroll(chat.log());
  await sized.resized();
  expect(chat.log().scrollTop).toBe(10 * ROW - 380);
});

test("older rows leave the line being read where it was", async () => {
  const chat = await mountList(page(answerRows(101, 200), 1, true));
  expect(chat.reads()).toHaveLength(1);
  await chat.scrollTo(530);
  expect(chat.params().at(-1)).toEqual({ id: "a", before: 101, limit: 100 });
  expect(screen.getByText("앞 내용을 불러오는 중…")).toBeInTheDocument();
  // A second look at the same place asks for nothing more.
  await chat.scrollTo(520);
  expect(chat.reads()).toHaveLength(2);
  const at = chat.top()!;
  expect(at.position).toBeLessThan(111);
  await chat.reply(page(answerRows(1, 100), 1));
  expect(chat.top()).toEqual(at);
  expect(screen.queryByText("앞 내용을 불러오는 중…")).not.toBeInTheDocument();
});

test("older rows that cannot be read say so without moving a row", async () => {
  const chat = await mountList(page(answerRows(101, 200), 1, true));
  await chat.scrollTo(530);
  const at = chat.top();
  await act(async () => chat.wire.fail("agents.timeline"));
  expect(button("다시 확인")).toBeInTheDocument();
  expect(screen.queryByText("앞 내용을 불러오는 중…")).not.toBeInTheDocument();
  expect(chat.top()).toEqual(at);
  // Not again by itself.
  await chat.scrollTo(520);
  expect(chat.reads()).toHaveLength(2);
  await act(async () => button("다시 확인")!.click());
  await chat.asked(3);
  await chat.reply(page([], 1));
  await waitFor(() => expect(chat.params().at(-1)).toEqual({ id: "a", before: 101, limit: 100 }));
});

test("the 301st row lets the first go, which can be read again", async () => {
  const chat = await mountList(page(answerRows(1, 300), 1));
  const feed = feedOf(chat.wire.client, "a");
  expect(feed.edges().older).toBe(false);
  await chat.push(answerRow(301));
  expect(feed.positions()).toHaveLength(300);
  expect(feed.edges().older).toBe(true);
  expect(chat.fromEnd()).toBe(0);
  expect(chat.drawn().at(-1)).toBe(301);
});

test("a window without the end reads on when the reader comes near its last row, and does not follow it", async () => {
  const chat = await farAbove();
  expect(chat.reads()).toHaveLength(2);
  await chat.scrollTo(8000);
  expect(chat.params().at(-1)).toEqual({ id: "a", before: 201, limit: 100 });
  await chat.scrollTo(chat.log().scrollHeight);
  expect(chat.following()).toBe(false);
  const at = chat.top();
  await chat.reply(page(answerRows(101, 200), 1, true));
  expect(chat.top()).toEqual(at);
  expect(feedOf(chat.wire.client, "a").positions()).toHaveLength(200);
});

test("the_list_waits_at_an_open_card", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  await chat.push(requestRow(11));
  const held = chat.log().scrollTop;
  expect(held).toBe(end(11));
  for (let position = 12; position <= 21; position++) await chat.push(answerRow(position));
  expect(chat.log().scrollTop).toBe(held);
  expect(chat.following()).toBe(true);
  // An answer on its way still leaves the card there.
  await chat.push(requestRow(11, { type: "answering", answer: { type: "choice", choice: "refuse" } }));
  expect(chat.log().scrollTop).toBe(held);
  await chat.push(closed(11));
  expect(chat.log().scrollTop).toBe(end(21));
});

test("a card that arrives with many rows after it is stopped at, and one read past does not call back", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  await chat.push(requestRow(11), ...answerRows(12, 25));
  expect(chat.log().scrollTop).toBe(end(11));
  await chat.scrollTo(chat.log().scrollHeight);
  await chat.push(answerRow(26));
  expect(chat.fromEnd()).toBe(0);
});

test("a card higher than the screen shows its beginning", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  sized.tall.set(11, 900);
  await chat.push(requestRow(11), answerRow(12));
  expect(chat.top()).toEqual({ position: 11, inside: 0 });
});

test("going to the end passes the open cards, and stops at the next one", async () => {
  const chat = await mountList(page([...answerRows(1, 9), requestRow(10), ...answerRows(11, 14)], 1));
  expect(chat.log().scrollTop).toBe(end(10));
  await act(async () => chat.list().toEnd());
  expect(chat.log().scrollTop).toBe(end(14));
  await chat.push(answerRow(15));
  expect(chat.log().scrollTop).toBe(end(15));
  await chat.push(requestRow(16), ...answerRows(17, 30));
  // The rows behind it are not all drawn: what counts is that the card is, whole.
  expect(chat.log().scrollTop).toBe(end(16));
});

test("a_card_in_use_is_not_moved", async () => {
  const chat = await mountList(page([...answerRows(1, 9), requestRow(10), ...answerRows(11, 12)], 1));
  await act(async () => chat.list().toEnd());
  expect(chat.log().scrollTop).toBe(end(12));
  fireEvent.pointerOver(within(article(chat, 10)).getByText("rm -rf build"));
  await chat.push(...answerRows(13, 15));
  expect(chat.log().scrollTop).toBe(end(12));
  sized.tall.set(15, 300);
  await sized.resized();
  expect(chat.log().scrollTop).toBe(end(12));
  sized.tall.delete(15);
  await sized.resized();
  await act(async () => void fireEvent.pointerLeave(chat.log()));
  expect(chat.log().scrollTop).toBe(end(15));

  await act(async () => article(chat, 10).focus());
  await chat.push(answerRow(16));
  expect(chat.log().scrollTop).toBe(end(15));
  // The window lost the focus, not the card.
  fireEvent.focusOut(article(chat, 10));
  await chat.push(answerRow(17));
  expect(chat.log().scrollTop).toBe(end(15));
  await act(async () => screen.getByLabelText("작성칸").focus());
  expect(chat.log().scrollTop).toBe(end(17));
});

test("the scroll of the list's own move is not taken for the reader's", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  await chat.push(requestRow(11), ...answerRows(12, 21));
  await act(async () => void fireEvent.scroll(chat.log()));
  expect(chat.following()).toBe(true);
  await chat.push(closed(11));
  expect(chat.log().scrollTop).toBe(end(21));
});

test("a wheel upwards stops the following at once", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  fireEvent.wheel(chat.log(), { deltaY: -10 });
  expect(chat.following()).toBe(false);
  await chat.push(answerRow(11));
  expect(chat.log().scrollTop).toBe(end(10));
});

test("a_wheel_with_nothing_above_keeps_following", async () => {
  const chat = await mountList(page(answerRows(1, 3), 1));
  fireEvent.wheel(chat.log(), { deltaY: -10 });
  expect(chat.following()).toBe(true);
  await chat.push(...answerRows(4, 10));
  expect(chat.log().scrollTop).toBe(end(10));
  // The scale of the display.
  fireEvent.wheel(chat.log(), { deltaY: -10, ctrlKey: true });
  expect(chat.following()).toBe(true);
  fireEvent.wheel(chat.log(), { deltaY: 10 });
  expect(chat.following()).toBe(true);
});

const command = (position: number, text = "a\nb", status: ItemStatus = "done") =>
  row(position, { kind: "command", command: "ls", output: { text, leftOut: 0 }, status });

test("opening_a_row_stops_following", async () => {
  const long = row(10, { kind: "answer", text: code, questions: [] });
  const chat = await mountList(page([...answerRows(1, 9), long], 1));
  sized.tall.set(10, 400);
  await act(async () => fireEvent.click(button("모두 보기 (41줄)")!));
  await sized.resized();
  await frames(3);
  expect(chat.log().scrollTop).toBe(end(10));
  await chat.push(answerRow(11));
  expect(chat.log().scrollTop).toBe(end(10));
  expect(chat.following()).toBe(false);
});

test("a fold is read where it was opened, and closed again the end is followed", async () => {
  const chat = await mountList(page([...answerRows(1, 9), command(10)], 1));
  sized.tall.set(10, 400);
  await act(async () => fireEvent.click(screen.getByRole("button", { name: /^\$ ls/ })));
  await sized.resized();
  await frames(3);
  await chat.push(answerRow(11));
  expect(chat.log().scrollTop).toBe(end(10));
  sized.tall.delete(10);
  await act(async () => fireEvent.click(screen.getByRole("button", { name: /^\$ ls/ })));
  await sized.resized();
  await chat.scrollTo(end(11));
  // Not awaited: two frames later the end is followed again, and a busy machine lets them pass in the wait.
  fireEvent.click(screen.getByRole("button", { name: /^\$ ls/ }));
  expect(chat.following()).toBe(false);
  await frames(3);
  expect(chat.following()).toBe(true);
});

test("a fold that is open from the start does not stop the list at a card", async () => {
  const chat = await mountList(page(answerRows(1, 10), 1));
  await chat.push(requestRow(11), row(12, { kind: "plan", text: "1" }), ...answerRows(13, 20));
  await act(() => new Promise((done) => setTimeout(done, 0)));
  await chat.push(closed(11));
  expect(chat.log().scrollTop).toBe(end(20));
});

test("an_open_answer_stays_mounted", async () => {
  const chat = await mountList(page(answerRows(1, 300), 1));
  await chat.scrollTo(0);
  await chat.push(...answerRows(301, 999), openRow(1000, "a", 1));
  expect(chat.drawn()).toContain(1);
  expect(chat.drawn().at(-1)).toBe(1000);
  expect(chat.drawn().length).toBeLessThanOrEqual(20);
  await chat.push(answerRow(1000));
  expect(chat.drawn()).not.toContain(1000);
});

test("a row with the focus or a secret that was typed stays mounted", async () => {
  fakeLayout();
  const secret = {
    name: "k",
    label: "열쇠",
    kind: "text" as const,
    options: [],
    preset: [],
    required: true,
    other: false,
    secret: true,
  };
  const asks: TimelineItem = {
    ...requestRow(50),
    body: {
      kind: "request",
      id: "q",
      ask: { type: "question", text: "?", fields: [secret] },
      answers: ["accept"],
      complete: true,
      state: { type: "open" },
    },
  };
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ChatTab task={chatTask("a")} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => wire.reply("agents.timeline", page([...answerRows(1, 49), asks, ...answerRows(51, 99)], 1)));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => wire.reply("agents.conversation", conversation({ id: "a" })));
  const log = screen.getByRole("log");
  const go = (top: number) =>
    act(async () => {
      log.scrollTop = top;
      fireEvent.scroll(log);
    });
  const input = log.querySelector<HTMLInputElement>("input[type=password]")!;
  await go(0);
  expect(input).not.toBeInTheDocument();
  await go(4500);
  const again = log.querySelector<HTMLInputElement>("input[type=password]")!;
  await act(async () => again.focus());
  await go(0);
  expect(again).toBeInTheDocument();
  await go(4500);
  await act(async () => void fireEvent.change(again, { target: { value: "x" } }));
  await act(async () => screen.getByLabelText("에이전트에게 보낼 지시").focus());
  await go(0);
  expect(again).toHaveValue("x");
});

test("the_button_says_whether_something_is_new", async () => {
  const chat = await mountList(page([...answerRows(1, 19), openRow(20, "a", 1)], 1));
  expect(button("맨 아래로")).not.toBeInTheDocument();
  await chat.scrollTo(300);
  expect(button("맨 아래로")).toBeInTheDocument();
  await chat.piece(20, 2, "b");
  expect(button("맨 아래로")).not.toBeInTheDocument();
  expect(chat.log().scrollTop).toBe(300);
  await act(async () => button("새 답변 보기")!.click());
  expect(chat.log().scrollTop).toBe(end(20));
  expect(chat.following()).toBe(true);
  expect(button("새 답변 보기")).not.toBeInTheDocument();
  expect(chat.log()).toHaveFocus();
  await chat.scrollTo(300);
  expect(button("맨 아래로")).toBeInTheDocument();
  await chat.push(answerRow(21));
  expect(button("새 답변 보기")).toBeInTheDocument();
});

test("a row asked for is brought to the top, and a last one is followed from there", async () => {
  const chat = await mountList(page(answerRows(1, 20), 1));
  let found: Promise<boolean>[] = [];
  await act(async () => {
    found = [chat.list().jump(3, "row")];
  });
  await frames(4);
  expect(await found[0]).toBe(true);
  expect(chat.top()).toEqual({ position: 3, inside: 0 });
  expect(chat.following()).toBe(false);
  await act(async () => {
    found = [chat.list().jump(19, "row")];
  });
  await frames(4);
  expect(await found[0]).toBe(true);
  expect(chat.following()).toBe(true);
});

test("a row that is not there leaves the reader at the end", async () => {
  const chat = await mountList(page(answerRows(1, 20), 1));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = chat.list().jump(21, "box");
  });
  await chat.reply(page([], 1));
  expect(await found).toBe(false);
  expect(chat.following()).toBe(true);
  expect(chat.log().scrollTop).toBe(end(20));
});

test("a_jump_does_not_take_the_focus_back", async () => {
  const seen = vi.fn();
  Object.assign(Element.prototype, { scrollIntoView: seen });
  const chat = await mountList(page(answerRows(901, 1000), 1, true));
  await act(async () => void chat.list().jump(3, "box"));
  await act(async () => screen.getByLabelText("작성칸").focus());
  await chat.reply(page(answerRows(1, 53), 1));
  await frames(4);
  expect(chat.top()).toEqual({ position: 3, inside: 0 });
  expect(screen.getByLabelText("작성칸")).toHaveFocus();
  expect(seen).not.toHaveBeenCalled();
  await act(async () => void chat.list().jump(5, "box"));
  await frames(4);
  expect(article(chat, 5)).toHaveFocus();
  // A low pane scrolls as a whole: the list itself may be out of sight.
  expect(seen.mock.contexts).toEqual([chat.log()]);
  Reflect.deleteProperty(Element.prototype, "scrollIntoView");
});

test("the_end_key_reads_the_last_page", async () => {
  const chat = await farAbove();
  const reads = chat.reads().length;
  await act(async () => void fireEvent.keyDown(chat.log(), { key: "End" }));
  expect(chat.params().slice(reads)).toEqual([{ id: "a" }]);
  await chat.reply(page(answerRows(901, 1000), 1, true));
  expect(chat.following()).toBe(true);
  expect(chat.fromEnd()).toBe(0);
  expect(chat.drawn().at(-1)).toBe(1000);
  expect(chat.reads()).toHaveLength(reads + 1);
});

test("the end asked for while a far row is read is the end", async () => {
  const chat = await mountList(page(answerRows(901, 1000), 1, true));
  await act(async () => void chat.list().jump(50, "row"));
  await act(async () => void fireEvent.keyDown(chat.log(), { key: "End" }));
  await chat.reply(page(answerRows(1, 100), 1));
  // The rows that are read take the place of the ones on screen: the reader is not left among them.
  fireEvent.wheel(chat.log(), { deltaY: -10 });
  await chat.reply(page(answerRows(901, 1000), 1, true));
  expect(chat.following()).toBe(true);
  expect(chat.drawn().at(-1)).toBe(1000);
});

test("home_reads_the_first_row", async () => {
  const chat = await mountList(page(answerRows(901, 1000), 1, true));
  await act(async () => void fireEvent.keyDown(chat.log(), { key: "Home" }));
  expect(chat.params().at(-1)).toEqual({ id: "a", before: 52, limit: 100 });
  await chat.reply(page(answerRows(1, 51), 1));
  await frames(4);
  expect(chat.top()).toEqual({ position: 1, inside: 0 });
  expect(chat.following()).toBe(false);
});

test("end_in_a_field_belongs_to_the_field", async () => {
  const chat = await mountList(page(answerRows(1, 20), 1));
  await chat.scrollTo(300);
  const field = document.createElement("input");
  article(chat, 5).append(field);
  expect(fireEvent.keyDown(field, { key: "End" })).toBe(true);
  expect(fireEvent.keyDown(field, { key: "Home" })).toBe(true);
  await frames(3);
  expect(chat.log().scrollTop).toBe(300);
  expect(fireEvent.keyDown(chat.log(), { key: "End" })).toBe(false);
  expect(chat.log().scrollTop).toBe(end(20));
});
