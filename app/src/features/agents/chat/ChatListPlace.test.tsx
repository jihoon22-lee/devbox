import { act, cleanup, configure, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";
import { openedOf } from "./opened";
import { readPlace, savePlace } from "./places";
import { forgetWindow } from "./submission";
import {
  answerRow,
  answerRows,
  changeVisibility,
  conversation,
  frames,
  mountList,
  openRow,
  timelinePage as page,
  requestRow,
  row,
  sizedList,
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

const code = `\`\`\`\n${"줄\n".repeat(41)}\`\`\``;
const button = (name: string) => screen.queryByRole("button", { name });
const article = (chat: { log(): HTMLElement }, position: number) =>
  chat.log().querySelector<HTMLElement>(`[data-row="${position}"]`)!;

const commandRow = (position: number) =>
  row(position, {
    kind: "command",
    command: "make",
    status: "done",
    exitCode: 0,
    output: { text: "줄", leftOut: 0 },
  });
const fold = (chat: { log(): HTMLElement }, position: number) =>
  article(chat, position).querySelector<HTMLElement>("button[aria-expanded]")!;
const isOpen = (button: HTMLElement) => button.getAttribute("aria-expanded") === "true";
const toggle = async (button: HTMLElement) => {
  const to = !isOpen(button);
  await act(async () => fireEvent.click(button));
  await frames(3);
  expect(isOpen(button)).toBe(to);
};

test.each([
  { position: 10, action: "Tab", follows: true },
  { position: 3, action: "Tab", follows: false },
  { position: 10, action: "wheel up", follows: false },
])("$action on request $position before the jump settles", async ({ position, action, follows }) => {
  const rows = [...answerRows(1, position - 1), requestRow(position), ...answerRows(position + 1, 10)];
  const chat = await mountList(page(rows, 1));
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
  try {
    await act(async () => void chat.list().jump(position, "box"));
    const card = article(chat, position);
    expect(card).toHaveFocus();
    expect(chat.fromEnd() === 0).toBe(position === 10);
    if (action === "Tab") fireEvent.keyDown(card, { key: "Tab" });
    else fireEvent.wheel(card, { deltaY: -10 });
    act(() => {
      for (let frame = 0; frame < 4; frame++) vi.advanceTimersToNextFrame();
    });
  } finally {
    vi.useRealTimers();
  }
  expect(chat.following()).toBe(follows);
  // More than the four extra rows drawn under the screen.
  const answered = requestRow(position, { type: "answered", answer: { type: "choice", choice: "refuse" } });
  await chat.push(answered, ...answerRows(11, 16));
  expect(chat.drawn().includes(16)).toBe(follows);
  expect(chat.fromEnd() === 0).toBe(follows);
});

describe("the place of the reader", () => {
  const pages = (count: number) => page(answerRows(1, count), 1);
  /** The same conversation read by a window that was opened anew. */
  const anew = () => ({ wire: new ProjectWire() });

  test("leaving_and_coming_back_shows_the_same_row", async () => {
    const chat = await mountList(pages(100));
    await chat.scrollTo(3050);
    const at = chat.top()!;
    expect(at.inside).toBeGreaterThan(0);
    chat.view.unmount();
    expect(readPlace("a", false)).toMatchObject({ position: at.position, offset: at.inside, last: 100 });
    // The first drawing already stands there.
    const back = await mountList(undefined, { wire: chat.wire });
    expect(back.top()).toEqual(at);
    expect(back.following()).toBe(false);
    await back.reply(page([], 1));
    await frames(4);
    expect(back.top()).toEqual(at);
    expect(feedOf(chat.wire.client, "a").edges().newer).toBe(false);
    back.view.unmount();
    openedOf("a").clear();
    const later = await mountList(pages(100), anew());
    await frames(4);
    expect(later.top()).toEqual(at);
    // A popout is another window.
    later.view.unmount();
    const popout = await mountList(pages(100), { ...anew(), popout: true });
    expect(popout.following()).toBe(true);
  });

  test("the rows around the place that the feed kept are shown again, not its first one", async () => {
    const chat = await mountList(page(answerRows(701, 1000), 1, true));
    await chat.scrollTo(3050);
    await chat.push(...answerRows(1001, 1300));
    const at = chat.top()!;
    chat.view.unmount();
    const feed = feedOf(chat.wire.client, "a");
    expect(feed.positions()).toHaveLength(300);
    expect(feed.positions()[0]).not.toBe(at.position);
    const back = await mountList(undefined, { wire: chat.wire });
    expect(back.top()).toEqual(at);
  });

  test("in a row with chunks it is the same chunk, and what was opened is still open", async () => {
    const text = `${code}\n\n${Array.from({ length: 3000 }, (_, i) => `문단 ${i}`).join("\n\n")}`;
    const rows = page([...answerRows(1, 9), row(10, { kind: "answer", text, questions: [] }), answerRow(11)], 1);
    const chat = await mountList(rows);
    expect(article(chat, 10).querySelectorAll("[data-chunk]").length).toBeGreaterThan(5);
    await chat.scrollTo(900);
    await act(async () => fireEvent.click(button("모두 보기 (41줄)")!));
    await chat.scrollTo(900 + 3 * ROW + 40);
    chat.view.unmount();
    expect(readPlace("a", false)).toMatchObject({ position: 10, chunk: 3, offset: 40 });
    // The chunks above have other heights when they are drawn anew.
    sizedList({ width: 800, height: VIEW, row: 130 });
    const back = await mountList(undefined, { wire: chat.wire });
    await frames(4);
    expect(back.top()).toEqual({ position: 10, inside: 3 * 130 + 40 });
    expect(button("모두 보기 (41줄)")).not.toBeInTheDocument();
  });

  test("a development build, which begins every list twice, shows the same row as well", async () => {
    const chat = await mountList(pages(100));
    await chat.scrollTo(3050);
    const at = chat.top()!;
    chat.view.unmount();
    configure({ reactStrictMode: true });
    onTestFinished(() => configure({ reactStrictMode: false }));
    const back = await mountList(undefined, { wire: chat.wire });
    await frames(4);
    expect(back.top()).toEqual(at);
    expect(back.following()).toBe(false);
  });

  test("a reader at the end comes back to the end", async () => {
    const chat = await mountList(pages(100));
    await chat.scrollTo(3050);
    chat.view.unmount();
    const back = await mountList(undefined, { wire: chat.wire });
    await act(async () => back.list().toEnd());
    back.view.unmount();
    expect(readPlace("a", false)).toBeUndefined();
    const again = await mountList(undefined, { wire: chat.wire });
    expect(again.following()).toBe(true);
    expect(again.fromEnd()).toBe(0);
  });

  test("what came meanwhile is new, also after another look at another tab", async () => {
    const chat = await mountList(pages(100));
    await chat.scrollTo(3050);
    chat.view.unmount();
    const back = await mountList(undefined, { wire: chat.wire });
    expect(button("맨 아래로")).toBeInTheDocument();
    await back.reply(page(answerRows(101, 102), 2));
    expect(button("새 답변 보기")).toBeInTheDocument();
    await frames(4);
    back.view.unmount();
    await mountList(undefined, { wire: chat.wire });
    expect(button("새 답변 보기")).toBeInTheDocument();
  });

  // With as many rows above it, the last one is let go while the reader is away.
  test.each([0, 400])(
    "an answer that grew before a look at another tab is still new, with %s older rows",
    async (older) => {
      const chat = await mountList(page([...answerRows(401, 499), openRow(500, "a", 1)], 1, older > 0));
      await chat.scrollTo(520);
      if (older) await chat.reply(page(answerRows(1, older), 1));
      await chat.scrollTo(520);
      await chat.piece(500, 2, "b");
      expect(button("새 답변 보기")).toBeInTheDocument();
      chat.view.unmount();
      await mountList(undefined, { wire: chat.wire });
      expect(button("새 답변 보기")).toBeInTheDocument();
    },
  );

  test("a place below the end of its row or its text, as high as they are now, is that end", async () => {
    // What was opened in a row is forgotten when the window is opened anew.
    savePlace("a", false, { position: 50, offset: 2000, last: 100, atMs: 1 });
    const chat = await mountList(page([...answerRows(1, 49), commandRow(50), ...answerRows(51, 100)], 1));
    await frames(4);
    expect(chat.top()).toEqual({ position: 51, inside: 0 });
    chat.view.unmount();
    savePlace("a", false, { position: 50, chunk: 0, offset: 2000, last: 100, atMs: 1 });
    openedOf("a").clear();
    const later = await mountList(pages(100), anew());
    await frames(4);
    expect(later.top()).toEqual({ position: 51, inside: 0 });
  });

  test("a place deep in a high row is found again without the heights of before", async () => {
    sized.tall.set(50, 3000);
    savePlace("a", false, { position: 50, offset: 2000, last: 100, atMs: 1 });
    const chat = await mountList(page([...answerRows(1, 49), commandRow(50), ...answerRows(51, 100)], 1));
    await frames(4);
    expect(chat.top()).toEqual({ position: 50, inside: 2000 });
  });

  test("a place below the text of an answer, at its questions, is found again", async () => {
    sized.tall.set(50, 400);
    savePlace("a", false, { position: 50, chunk: 0, offset: 250, last: 100, atMs: 1 });
    const chat = await mountList(pages(100));
    await frames(4);
    expect(chat.top()).toEqual({ position: 50, inside: 250 });
  });

  test("a place in a text that is folded now is the top of its row", async () => {
    savePlace("a", false, { position: 50, chunk: 2, offset: 30, last: 100, atMs: 1 });
    const thinking = row(50, { kind: "thinking", text: "생각" });
    const chat = await mountList(page([...answerRows(1, 49), thinking, ...answerRows(51, 100)], 1));
    await frames(4);
    expect(chat.top()).toEqual({ position: 50, inside: 0 });
    // The list has arrived: the place is kept again.
    chat.view.unmount();
    expect(readPlace("a", false)).toMatchObject({ position: 50, offset: 0 });
  });

  test("a fold stays as it was left while its row is away", async () => {
    const said = row(52, {
      kind: "tool",
      name: "/context",
      input: "",
      output: { text: "문맥", leftOut: 0 },
      status: "done",
    });
    const chat = await mountList(
      page([...answerRows(1, 49), commandRow(50), commandRow(51), said, ...answerRows(53, 100)], 1),
    );
    await chat.scrollTo(4900);
    await toggle(fold(chat, 50));
    await toggle(fold(chat, 52));
    await chat.scrollTo(1000);
    expect(article(chat, 50)).toBeNull();
    await chat.scrollTo(4900);
    expect(isOpen(fold(chat, 50))).toBe(true);
    expect(isOpen(fold(chat, 51))).toBe(false);
    expect(isOpen(fold(chat, 52))).toBe(false);
    await toggle(fold(chat, 50));
    await chat.scrollTo(1000);
    await chat.scrollTo(4900);
    expect(isOpen(fold(chat, 50))).toBe(false);
  });

  test("a place inside an opened output is found again after a look at another tab", async () => {
    sized.view.fold = 900;
    const chat = await mountList(page([...answerRows(1, 49), commandRow(50), ...answerRows(51, 100)], 1));
    await chat.scrollTo(4900);
    await toggle(fold(chat, 50));
    await sized.resized();
    const { transform } = article(chat, 50).parentElement!.style;
    await chat.scrollTo(Number(/translateY\((.*)px\)/.exec(transform)?.[1]) + 640);
    const at = chat.top()!;
    expect(at).toEqual({ position: 50, inside: 640 });
    chat.view.unmount();
    const back = await mountList(undefined, { wire: chat.wire });
    await sized.resized();
    await frames(4);
    expect(isOpen(fold(back, 50))).toBe(true);
    expect(back.top()).toEqual(at);
  });

  test("a place that is far above is read before anything is shown", async () => {
    savePlace("a", false, { position: 50, offset: 20, last: 1000, atMs: 1 });
    const chat = await mountList(page(answerRows(901, 1000), 1, true));
    expect(chat.log().querySelector("article")).not.toBeVisible();
    await waitFor(() => expect(chat.params().at(-1)).toEqual({ id: "a", before: 101, limit: 100 }));
    await chat.reply(page(answerRows(1, 100), 1));
    await frames(4);
    expect(chat.top()).toEqual({ position: 50, inside: 20 });
    expect(article(chat, 50)).toBeVisible();
    expect(button("맨 아래로")).toBeInTheDocument();
  });

  test("a place whose row is gone opens at the end", async () => {
    savePlace("a", false, { position: 500, offset: 20, last: 500, atMs: 1 });
    const chat = await mountList(pages(100));
    await waitFor(() => expect(chat.reads().length).toBe(2));
    await chat.reply(page([], 1));
    await waitFor(() => expect(chat.following()).toBe(true));
    expect(chat.fromEnd()).toBe(0);
    expect(article(chat, 100)).toBeVisible();
  });

  test("a place that cannot be read is not asked for again by itself", async () => {
    savePlace("a", false, { position: 50, offset: 20, last: 1000, atMs: 1 });
    const chat = await mountList(page(answerRows(901, 1000), 1, true));
    await waitFor(() => expect(chat.reads()).toHaveLength(2));
    await act(async () => chat.wire.fail("agents.timeline"));
    await frames(4);
    expect(chat.reads()).toHaveLength(2);
    await act(async () => button("다시 확인")!.click());
    await chat.asked(3);
    await chat.reply(page([], 1));
    await waitFor(() => expect(chat.params().at(-1)).toEqual({ id: "a", before: 101, limit: 100 }));
    await chat.reply(page(answerRows(1, 100), 1));
    await frames(4);
    expect(chat.top()).toEqual({ position: 50, inside: 20 });
    expect(article(chat, 50)).toBeVisible();
  });

  test("a place is read also when the state of the conversation could not be read before", async () => {
    const chat = await mountList(page(answerRows(901, 1000), 1, true));
    await act(async () => chat.wire.fail("agents.conversation"));
    chat.view.unmount();
    savePlace("a", false, { position: 50, offset: 20, last: 1000, atMs: 1 });
    const back = await mountList(undefined, { wire: chat.wire });
    expect(button("다시 확인")).toBeInTheDocument();
    // What happened since is read first.
    await back.reply(page([], 1));
    await waitFor(() => expect(back.params()).toContainEqual({ id: "a", before: 101, limit: 100 }));
    // Once: it is not asked for again when that fails too.
    const { length } = back.reads();
    await act(async () => chat.wire.fail("agents.timeline"));
    await act(async () => chat.wire.fail("agents.conversation"));
    await frames(4);
    expect(back.reads()).toHaveLength(length);
  });

  test("a place is shown also when the state of the conversation could not be read meanwhile", async () => {
    savePlace("a", false, { position: 50, offset: 20, last: 1000, atMs: 1 });
    const chat = await mountList(page(answerRows(901, 1000), 1, true));
    await waitFor(() => expect(chat.reads()).toHaveLength(2));
    await act(async () => chat.wire.fail("agents.conversation"));
    expect(button("다시 확인")).toBeInTheDocument();
    await chat.reply(page(answerRows(1, 100), 1));
    await frames(4);
    expect(chat.reads()).toHaveLength(2);
    expect(chat.top()).toEqual({ position: 50, inside: 20 });
    expect(article(chat, 50)).toBeVisible();
  });

  test("a place waits for a lost connection and is not given up", async () => {
    savePlace("a", false, { position: 50, offset: 20, last: 1000, atMs: 1 });
    const chat = await mountList(page(answerRows(901, 1000), 1, true));
    await waitFor(() => expect(chat.reads()).toHaveLength(2));
    await chat.reconnect();
    await chat.asked(3);
    await chat.reply(page([], 1));
    await waitFor(() => expect(chat.params().at(-1)).toEqual({ id: "a", before: 101, limit: 100 }));
    expect(readPlace("a", false)).toMatchObject({ position: 50 });
    await chat.reply(page(answerRows(1, 100), 1));
    await frames(4);
    expect(chat.top()).toEqual({ position: 50, inside: 20 });
  });

  test("the reader's own move ends the way back", async () => {
    savePlace("a", false, { position: 50, offset: 20, last: 1000, atMs: 1 });
    const chat = await mountList(page(answerRows(901, 1000), 1, true));
    await waitFor(() => expect(chat.reads()).toHaveLength(2));
    await act(async () => void fireEvent.keyDown(chat.log(), { key: "End" }));
    await chat.reply(page(answerRows(1, 100), 1));
    await chat.reply(page(answerRows(901, 1000), 1, true));
    await frames(4);
    expect(chat.following()).toBe(true);
    expect(article(chat, 1000)).toBeVisible();
  });

  test("it is kept a second after the list stood still, and when the window is hidden or closed", async () => {
    const chat = await mountList(pages(100));
    const kept = () => readPlace("a", false);
    const here = () => ({ position: chat.top()!.position, offset: chat.top()!.inside });
    await chat.scrollTo(3050);
    expect(kept()).toBeUndefined();
    await act(() => new Promise((done) => setTimeout(done, 1050)));
    expect(kept()).toMatchObject(here());
    await chat.scrollTo(4070);
    expect(kept()).not.toMatchObject(here());
    window.dispatchEvent(new Event("pagehide"));
    expect(kept()).toMatchObject(here());
    await chat.scrollTo(5010);
    visibility = "hidden";
    await changeVisibility();
    expect(kept()).toMatchObject(here());
  });
});

describe("sending", () => {
  async function tab(over: Parameters<typeof conversation>[0] = {}) {
    useDrafts.getState().set("a", "다음 일");
    useSending.setState({ keys: {} });
    forgetWindow();
    const wire = new ProjectWire();
    render(
      <RpcProvider client={wire.client}>
        <ChatTab task={chatTask("a")} />
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
    await act(async () => wire.reply("agents.timeline", page(answerRows(1, 20), 1)));
    await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
    await act(async () => wire.reply("agents.conversation", conversation({ id: "a", ...over })));
    const log = screen.getByRole("log");
    await act(async () => {
      log.scrollTop = 300;
      fireEvent.scroll(log);
    });
    const answered = async (state: string) => {
      await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
      const { requestId } = wire.request("agents.submit").params as { requestId: string };
      const content = { type: "text", text: "다음 일" };
      expect(wire.request("agents.submit").params).toMatchObject({ content });
      const row = { id: requestId, content, state, reason: null, version: 1, atMs: 1 };
      await act(async () => wire.reply("agents.submit", row));
    };
    return { log, answered, wire };
  }

  test("sending_goes_to_the_end", async () => {
    const { log, answered } = await tab();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: /^보내기/ })));
    expect(log.scrollTop).toBe(300);
    await answered("sending");
    expect(log.scrollTop).toBe(log.scrollHeight - VIEW);
    expect(log).toHaveAttribute("data-following", "true");
  });

  const answering = {
    turn: { id: "t", by: "user" as const, startedMs: 1 },
    features: { steer: true, compact: false, slashText: false, work: false, images: false },
  };

  test("so does an instruction that joins the answer", async () => {
    const { log, answered } = await tab(answering);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "지금 개입" })));
    expect(log.scrollTop).toBe(300);
    await answered("sending");
    expect(log.scrollTop).toBe(log.scrollHeight - VIEW);
  });

  test("and one that takes the place of the answer, once it is taken", async () => {
    const { log, answered, wire } = await tab(answering);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "중단하고 보내기" })));
    expect(screen.queryByRole("dialog")).toBeNull();
    // The composer has the focus: the button that had it is gone.
    await waitFor(() => expect(screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" })).toHaveFocus());
    await act(async () => wire.reply("agents.interrupt", {}));
    await act(async () => feedOf(wire.client, "a").accept(conversation({ id: "a", head: 2 })));
    expect(log.scrollTop).toBe(300);
    await answered("sending");
    expect(log.scrollTop).toBe(log.scrollHeight - VIEW);
  });

  test("an instruction that waits, or was taken back before, moves nothing", async () => {
    const { log, answered } = await tab({ turn: { id: "t", by: "user", startedMs: 1 } });
    await act(async () => fireEvent.click(screen.getByRole("button", { name: /전송 예약/ })));
    await answered("queued");
    expect(log.scrollTop).toBe(300);
    cleanup();

    const again = await tab();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: /^보내기/ })));
    await again.answered("withdrawn");
    expect(again.log.scrollTop).toBe(300);
  });
});
