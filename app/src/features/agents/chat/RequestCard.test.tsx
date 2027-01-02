import { act, cleanup, createEvent, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatAsk, ChatItemBody, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import * as words from "./chatText";
import * as blocks from "./markdown/Blocks";
import { fakeLayout } from "./test-layout";
import { sizedList } from "./testing";

let now = 1000;
let place: ReturnType<typeof fakeLayout>;
/** `ms` after the frame that shows what has just been drawn: a card counts from there. */
const later = async (ms: number) => {
  await act(() => new Promise<void>((done) => requestAnimationFrame(() => setTimeout(done, 1))));
  now += ms;
};
beforeEach(() => {
  now = 1000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  place = fakeLayout();
  sizedList({ width: 800, height: 600, row: 100 });
  useDrafts.setState({ text: {}, revisions: {} });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type Body = Extract<ChatItemBody, { kind: "request" }>;
const permission = (subject: string): ChatAsk => ({
  type: "permission",
  action: "command",
  subject,
  files: [{ path: "a.txt", change: { type: "edit" }, diff: "+one", leftOut: 0 }],
});
function card(position: number, over: Partial<Body> = {}, shown = `shown-${position}`): TimelineItem {
  const state: RequestState = over.state ?? { type: "open" };
  return {
    position,
    atMs: position,
    turn: null,
    open: state.type === "open" || state.type === "answering",
    body: {
      kind: "request",
      id: `r${position}`,
      ask: permission(`command-${position}`),
      answers: ["allowOnce", "allowChat", "refuse", "refuseAndStop"],
      complete: true,
      ...over,
      state,
    },
    part: 0,
    shown: state.type === "open" ? shown : null,
  };
}
const answered = (position: number) =>
  card(position, { state: { type: "answered", answer: { type: "choice", choice: "refuse" } } });

async function mount(items: TimelineItem[], over: Parameters<typeof conversation>[1] = {}) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ChatTab task={chatTask("c")} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => wire.reply("agents.timeline", { items, change: 1, more: false }));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => wire.reply("agents.conversation", conversation("c", over)));
  // React Query tells its readers in a later task.
  await act(() => new Promise((done) => setTimeout(done, 10)));
  let change = 1;
  /** A change notice and the answer to the read it asks for. */
  const push = async (...rows: TimelineItem[]) => {
    const reads = wire.requests("agents.timeline").length;
    const sub = wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
    await act(async () =>
      wire.deliver({
        type: "event",
        subId: sub.id,
        rev: "2",
        payload: { id: "c", change: ++change, head: 0, live: [] },
      }),
    );
    await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(reads + 1));
    await act(async () => wire.reply("agents.timeline", { items: rows, change, more: false }));
  };
  /** Answers the read of one row. */
  const row = async (item: TimelineItem) => {
    await waitFor(() => expect(wire.requests("agents.timeline").at(-1)).toMatchObject({ params: { limit: 1 } }));
    await act(async () => wire.reply("agents.timeline", { items: [item], change, more: false }));
  };
  const sent = () => wire.requests("agents.respond");
  return { wire, push, row, sent };
}
const button = (name: string) => screen.getByRole("button", { name });
const expectOff = (element: HTMLElement) => expect(element).toHaveAttribute("aria-disabled", "true");
const expectOn = (element: HTMLElement) => expect(element).not.toHaveAttribute("aria-disabled");
const allow = () => button("이번만 허용");
/** Those of the cards, without the one that copies the row. */
const buttons = () =>
  within(screen.getByRole("log"))
    .queryAllByRole("button")
    .filter((each) => each.closest("[data-row-text]"))
    .map((each) => each.textContent);
const box = (position: number) => screen.getByRole("log").querySelector(`[data-row="${position}"]`);
/** Enter on the focused button as a browser does it: the press clicks unless it is cancelled. */
function enter(repeat = false) {
  const target = document.activeElement as HTMLElement;
  const press = createEvent.keyDown(target, { key: "Enter", repeat });
  fireEvent(target, press);
  if (!press.defaultPrevented && target instanceof HTMLButtonElement) fireEvent.click(target);
}

test("a card shows everything it asks for", async () => {
  await mount([
    card(1, {
      ask: { ...permission("rm -rf build"), folder: "/work/x", reason: "정리" } as ChatAsk,
    }),
  ]);
  const log = screen.getByRole("log");
  for (const words of ["명령을 실행하려고 합니다", "rm -rf build", "/work/x", "정리", "수정 a.txt", "+one"])
    expect(log.textContent).toContain(words);
  expect(log.querySelector("details")).toBeNull();
});

test.each([
  ["files", "파일을 바꾸려고 합니다"],
  ["access", "권한을 더 요청합니다"],
  ["tool", "도구를 쓰려고 합니다"],
] as const)("a %s permission is titled", async (action, title) => {
  await mount([card(1, { ask: { type: "permission", action, subject: "s", files: [] } })]);
  expect(screen.getByText(title)).toBeInTheDocument();
});

test("only_offered_choices_are_drawn", async () => {
  await mount([card(1, { answers: ["refuse", "allowOnce"] })]);
  expect(buttons()).toEqual(["거절", "이번만 허용"]);
});

test("the_answer_carries_what_was_shown", async () => {
  const chat = await mount([card(1)], { generation: 4 });
  await later(600);
  await act(async () => fireEvent.click(button("이 대화에서 계속 허용")));
  expect(chat.sent()).toHaveLength(1);
  expect(chat.sent()[0]).toMatchObject({
    params: {
      id: "c",
      generation: 4,
      request: "r1",
      shown: "shown-1",
      answer: { type: "choice", choice: "allowChat" },
    },
  });
  // Locked while the answer is on its way.
  expectOff(button("거절"));
});

test("a_late_enter_does_not_answer_the_next_request", async () => {
  const chat = await mount([card(1)]);
  button("거절").focus();
  await act(async () => enter());
  expect(chat.sent()).toHaveLength(1);
  await act(async () => enter(true));
  await chat.push(answered(1), card(2));
  await act(async () => enter(true));
  await later(600);
  await act(async () => enter(true));
  expect(chat.sent()).toHaveLength(1);
  // A held Tab goes on to the next one.
  expect(fireEvent.keyDown(allow(), { key: "Tab", repeat: true })).toBe(true);
});

test("a_click_aimed_at_the_former_card_allows_nothing", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await chat.push(answered(1), card(2));
  await later(100);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
  expect(chat.sent()[0]).toMatchObject({ params: { request: "r2", shown: "shown-2" } });
});

const wait = (ms: number) => act(() => new Promise<void>((done) => setTimeout(done, ms)));

test("a press just after its button moved allows nothing but may refuse", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  // Nothing renders: the press itself finds the button somewhere else.
  place.y = 144;
  await act(async () => fireEvent.click(allow()));
  await later(400);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await act(async () => fireEvent.click(button("거절")));
  expect(chat.sent()).toHaveLength(1);
});

test("a move is counted from when it was seen, not from the press", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  place.y = 144;
  await wait(250);
  await later(400);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await later(200);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
});

test("what changes while the button stands still holds nothing up", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await chat.push({ ...answered(2), position: 2 });
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
});

test("an answer by keyboard keeps its focus until the button goes", async () => {
  const chat = await mount([card(1)]);
  button("거절").focus();
  await act(async () => enter());
  // Chromium drops the focus of a `disabled` button, jsdom does not.
  expect(button("거절")).not.toHaveAttribute("disabled");
  expect(document.activeElement).toBe(button("거절"));
  await chat.push(answered(1), card(2));
  expect(document.activeElement).toBe(box(1));
});

test("a held Enter that runs past the guard allows nothing", async () => {
  const chat = await mount([card(1)]);
  allow().focus();
  await act(async () => enter());
  await later(600);
  await act(async () => enter(true));
  await act(async () => enter(true));
  expect(chat.sent()).toHaveLength(0);
});

test("an answer the tool did not take unlocks the card", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  await act(async () => chat.wire.reply("agents.respond", { rev: "3" }));
  // The daemon has put the request back.
  await chat.row(card(1));
  await waitFor(() => expectOn(allow()), { timeout: 3000 });
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(2);
});

test("a read that fails leaves the card locked, is tried less often and says nothing once it succeeds", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  await act(async () => chat.wire.reply("agents.respond", { rev: "3" }));
  const reads = () => chat.wire.requests("agents.timeline").length;
  /** When each read was asked for. `performance.now` is the test's own. */
  const at: number[] = [];
  let count = reads() - 1;
  const next = async () => {
    await waitFor(() => expect(reads()).toBeGreaterThan(count), { timeout: 3000 });
    count = reads();
    at.push(Date.now());
  };
  for (let i = 0; i < 2; i++) {
    await next();
    await act(async () => chat.wire.fail("agents.timeline"));
  }
  expectOff(allow());
  expect(screen.getByRole("button", { name: "다시 확인" })).toBeInTheDocument();
  await next();
  // Half a second, then a second: a timer is never early.
  expect(at[1]! - at[0]!).toBeGreaterThanOrEqual(450);
  expect(at[2]! - at[1]!).toBeGreaterThanOrEqual(900);
  await chat.row(card(1));
  await waitFor(() => expectOn(allow()), { timeout: 3000 });
  expect(screen.queryByRole("button", { name: "다시 확인" })).not.toBeInTheDocument();
});

test("a button nothing shows takes no yes, and counts again once it shows", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  // Under the edge of the list, a dialog or a menu: its rectangle stays the same.
  place.covered = true;
  await wait(250);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  place.covered = false;
  await act(async () => fireEvent.click(allow()));
  await later(400);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await later(200);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
});

test("a press before the card's first frame allows nothing", async () => {
  const frames: FrameRequestCallback[] = [];
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => frames.push(callback));
  const chat = await mount([card(1)]);
  now += 600;
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await act(async () => {
    for (const frame of frames.splice(0)) frame(now);
  });
  await wait(20);
  now += 100;
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  now += 500;
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
});

test("a hidden window is not looked at, and counts again when it shows", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  const state = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
  const looks = place.looks;
  await wait(250);
  expect(place.looks).toBe(looks);
  state.mockReturnValue("visible");
  await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
});

test("a press while the window is away allows nothing, and the count starts after the first frame back", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  const state = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  const frames: FrameRequestCallback[] = [];
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => frames.push(callback));
  state.mockReturnValue("visible");
  await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
  // Nothing has been drawn since: however long it takes, the count has not begun.
  now += 600;
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await act(async () => {
    for (const frame of frames.splice(0)) frame(now);
  });
  await wait(20);
  now += 600;
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
});

test("a_request_that_changes_in_place_counts_again", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  allow().focus();
  await chat.push(card(1, { ask: permission("another") }, "shown-new"));
  await later(10);
  await act(async () => enter());
  expect(document.activeElement).toBe(box(1));
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(0);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
  expect(chat.sent()[0]).toMatchObject({ params: { shown: "shown-new" } });
});

test("a_lost_answer_unlocks_the_card", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
  await act(async () => chat.wire.close());
  expectOff(button("거절"));
  // Nothing can be read, so nothing unlocks.
  await act(() => new Promise((done) => setTimeout(done, 700)));
  expectOff(button("거절"));
  const reads = chat.wire.requests("agents.timeline").length;
  await act(async () => chat.wire.connect());
  // The read of the resync, then the reads of this row.
  await waitFor(() => expect(chat.wire.requests("agents.timeline").length).toBeGreaterThan(reads));
  await act(async () => chat.wire.reply("agents.timeline", { items: [], change: 1, more: false }));
  // Its own try comes a moment after the resync has read the row.
  await waitFor(
    () => {
      chat.wire.reply("agents.timeline", { items: [card(1)], change: 1, more: false });
      expectOn(allow());
    },
    { timeout: 3000 },
  );
  await later(100);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
  // The connection is told by the window, not by the card.
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(2);
});

test("a connection that returns cuts the wait short and starts it at half a second again", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  await act(async () => chat.wire.reply("agents.respond", { rev: "3" }));
  await act(async () => chat.wire.close());
  // Tries at 0, 0.5 and 1.5 s have failed: the next one is two seconds after the last.
  await act(() => new Promise((done) => setTimeout(done, 1800)));
  const rows = () => chat.wire.requests("agents.timeline").filter((m) => (m.params as { limit?: number }).limit === 1);
  const before = rows().length;
  const reads = chat.wire.requests("agents.timeline").length;
  await act(async () => chat.wire.connect());
  // The read of the resync goes first in the line.
  await waitFor(() => expect(chat.wire.requests("agents.timeline").length).toBeGreaterThan(reads));
  await act(async () => chat.wire.reply("agents.timeline", { items: [], change: 1, more: false }));
  await waitFor(() => expect(rows()).toHaveLength(before + 1), { timeout: 1200 });
  await act(async () => chat.wire.deliver({ type: "response", id: rows().at(-1)!.id, error: { code: "internal" } }));
  await waitFor(() => expect(rows()).toHaveLength(before + 2), { timeout: 2500 });
});

test("a refusal of the daemon is said and unlocks the card", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await act(async () => fireEvent.click(allow()));
  await act(async () =>
    chat.wire.deliver({ type: "response", id: chat.sent()[0]!.id, error: { code: "agents.chat_off" } }),
  );
  await chat.row(card(1));
  expect(screen.getByRole("alert")).toHaveTextContent("도구가 종료된 상태입니다");
  await later(100);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(1);
  // Unlocked: it takes a press again once it has stood. Its look waits for that too, on a real clock.
  await later(600);
  await act(async () => fireEvent.click(allow()));
  expect(chat.sent()).toHaveLength(2);
});

test("an_incomplete_card_offers_no_yes", async () => {
  const fields = [
    {
      name: "q1",
      label: "색",
      kind: "text" as const,
      options: [],
      preset: [],
      required: false,
      other: false,
      secret: false,
    },
  ];
  await mount([
    card(1, { complete: false, answers: ["refuse"] }),
    card(2, { complete: false, answers: ["refuse"], ask: { type: "question", text: "?", fields } }),
  ]);
  expect(screen.getAllByText("내용을 모두 보일 수 없어 거절만 할 수 있습니다.")).toHaveLength(2);
  expect(buttons()).toEqual(["거절", "거절"]);
  expect(screen.queryByRole("textbox", { name: "색" })).not.toBeInTheDocument();
});

test("two_windows", async () => {
  const chat = await mount([card(1)]);
  await chat.push(answered(1));
  expect(buttons()).toEqual([]);
  expect(screen.getByText("거절함")).toBeInTheDocument();
});

test("a_card_never_takes_the_focus", async () => {
  const chat = await mount([]);
  const composer = screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
  composer.focus();
  await chat.push(card(1));
  expect(allow()).toBeInTheDocument();
  expect(document.activeElement).toBe(composer);
  await act(async () => fireEvent.keyDown(composer, { key: "Enter", ctrlKey: true }));
  expect(chat.sent()).toHaveLength(0);
});

test.each([
  ["stopping", { stopping: 5 }],
  ["interrupting", { interrupting: true }],
] as const)("nothing can be allowed while %s", async (_name, state) => {
  const question: ChatAsk = { type: "question", text: "?", fields: [] };
  const field = { name: "q1", label: "색", kind: "text" as const, options: [], preset: [], required: false };
  const form: ChatAsk = { type: "question", text: "?", fields: [{ ...field, other: false, secret: false }] };
  const chat = await mount(
    [card(1), card(2, { ask: question, answers: ["accept", "refuse"] }), card(3, { ask: form, answers: [] })],
    state,
  );
  await later(600);
  for (const name of ["이번만 허용", "이 대화에서 계속 허용", "확인", "답 보내기"]) {
    expectOff(button(name));
    await act(async () => fireEvent.click(button(name)));
  }
  expect(chat.sent()).toHaveLength(0);
  expectOn(button("거절하고 중단"));
  await act(async () => fireEvent.click(screen.getAllByRole("button", { name: "거절" })[0]!));
  expect(chat.sent()).toHaveLength(1);
});

describe("a_row_that_throws_leaves_the_others", () => {
  const said = (position: number, text: string): TimelineItem => ({
    ...card(position),
    open: false,
    shown: null,
    body: { kind: "answer", text, questions: [] },
  });
  beforeEach(() => void vi.spyOn(console, "error").mockImplementation(() => {}));

  it("shows the stored text of the one row", async () => {
    const real = blocks.drawChunk;
    vi.spyOn(blocks, "drawChunk").mockImplementation((chunk, index, context) => {
      if (chunk[0]?.kind === "node" && chunk[0].text.includes("둘째")) throw new Error("cannot draw");
      return real(chunk, index, context);
    });
    await mount([said(1, "첫째"), said(2, "**둘째**"), said(3, "셋째")]);
    expect(screen.getByText("첫째")).toBeInTheDocument();
    expect(screen.getByText("셋째")).toBeInTheDocument();
    expect(screen.getByText("이 항목을 그리지 못했습니다")).toBeInTheDocument();
    expect(screen.getByText("**둘째**", { selector: "pre" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "거절" })).not.toBeInTheDocument();
  });

  it("leaves only the way to refuse on an open request", async () => {
    vi.spyOn(words, "changeText").mockImplementation(() => {
      throw new Error("cannot draw");
    });
    const chat = await mount([said(1, "첫째"), card(2), said(3, "셋째")]);
    expect(screen.getByText("첫째")).toBeInTheDocument();
    expect(screen.getByText("셋째")).toBeInTheDocument();
    expect(screen.getByText("이 항목을 그리지 못했습니다")).toBeInTheDocument();
    expect(document.querySelector("pre")).toHaveTextContent("command-2");
    expect(screen.queryByRole("button", { name: "이번만 허용" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /계속 허용/ })).not.toBeInTheDocument();
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "거절" })));
    expect(chat.sent().map((request) => request.params)).toMatchObject([
      { request: "r2", shown: "shown-2", answer: { type: "choice", choice: "refuse" } },
    ]);
  });
});

test("simultaneous child questions carry the selected child card and generation", async () => {
  const chat = await mount([card(1, { requester: "검토 A" }), card(2, { requester: "검토 B" })], { generation: 8 });
  const first = screen.getByText("검토 A").closest<HTMLElement>("[data-request]");
  const second = screen.getByText("검토 B").closest<HTMLElement>("[data-request]");
  expect(first).toHaveAttribute("data-request", "r1");
  expect(second).toHaveAttribute("data-request", "r2");
  await later(600);
  await act(async () => fireEvent.click(within(second!).getByRole("button", { name: "이번만 허용" })));
  expect(chat.sent()).toHaveLength(1);
  expect(chat.sent()[0]).toMatchObject({ params: { id: "c", generation: 8, request: "r2", shown: "shown-2" } });
});
