import { act, cleanup, createEvent, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatAsk, ChatField, ChatFile, ChatItemBody, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { openedOf } from "./opened";
import { fakeLayout } from "./test-layout";
import { answerRows, row as rowOf, sizedList } from "./testing";

let now = 1000;
/** `ms` after the frame that shows what has just been drawn: a card counts from there. */
const later = async (ms: number) => {
  await act(() => new Promise<void>((done) => requestAnimationFrame(() => setTimeout(done, 1))));
  now += ms;
};
beforeEach(() => {
  now = 1000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  fakeLayout();
  sizedList({ width: 800, height: 600, row: 100 });
  useDrafts.setState({ text: {}, revisions: {} });
  openedOf("c").clear();
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type Body = Extract<ChatItemBody, { kind: "request" }>;
type Permission = Extract<ChatAsk, { type: "permission" }>;
const permission = (over: Partial<Permission> = {}): ChatAsk => ({
  type: "permission",
  action: "command",
  subject: "touch a.txt",
  files: [],
  ...over,
});
const file = (diff: string, over: Partial<ChatFile> = {}): ChatFile => ({
  path: "a.txt",
  change: { type: "edit" },
  diff,
  leftOut: 0,
  ...over,
});
const changes = (...files: ChatFile[]) => permission({ action: "files", subject: "", files });
const plus = (count: number, mark = "줄") => Array.from({ length: count }, (_, at) => `+${mark}${at + 1}`).join("\n");
function card(position: number, over: Partial<Body> = {}, shown = `shown-${position}`): TimelineItem {
  const state: RequestState = over.state ?? { type: "open" };
  const body: Body = {
    kind: "request",
    id: `r${position}`,
    ask: permission(),
    answers: ["allowOnce", "refuse"],
    complete: true,
    ...over,
    state,
  };
  const open = state.type === "open" || state.type === "answering";
  return rowOf(position, body, { open, shown: state.type === "open" ? shown : null });
}
const answering: RequestState = { type: "answering", answer: { type: "choice", choice: "allowOnce" } };
const refused: RequestState = { type: "answered", answer: { type: "choice", choice: "refuse" } };

async function mount(items: TimelineItem[], over: Parameters<typeof conversation>[1] = {}, task = chatTask("c")) {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <ChatTab task={task} />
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
    const payload = { id: "c", change: ++change, head: 0, live: [] };
    await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload }));
    await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(reads + 1));
    await act(async () => wire.reply("agents.timeline", { items: rows, change, more: false }));
  };
  /** Answers the read of one row. */
  const reread = async (item: TimelineItem) => {
    await waitFor(() => expect(wire.requests("agents.timeline").at(-1)).toMatchObject({ params: { limit: 1 } }));
    await act(async () => wire.reply("agents.timeline", { items: [item], change, more: false }));
  };
  const sent = () => wire.requests("agents.respond");
  const refuse = (code: string) =>
    act(async () => wire.deliver({ type: "response", id: sent().at(-1)!.id, error: { code } }));
  return { wire, view, push, reread, refuse, sent };
}
const log = () => screen.getByRole("log");
const button = (name: string) => screen.getByRole("button", { name });
const allow = () => button("이번만 허용");
const all = () => screen.queryByRole("button", { name: /^모두 보기/ });
const press = (element: HTMLElement) => act(async () => fireEvent.click(element));
const expectOff = (element: HTMLElement) => expect(element).toHaveAttribute("aria-disabled", "true");
const expectOn = (element: HTMLElement) => expect(element).not.toHaveAttribute("aria-disabled");
const box = (position: number) => log().querySelector(`[data-row="${position}"]`);
const WAITS = "변경 내용을 모두 펼친 뒤 허용할 수 있습니다.";
const REFUSES = "내용을 모두 보일 수 없어 거절만 할 수 있습니다.";
/** Enter on the focused button as a browser does it: the press clicks unless it is cancelled. */
function enter() {
  const target = document.activeElement as HTMLElement;
  const key = createEvent.keyDown(target, { key: "Enter" });
  fireEvent(target, key);
  if (!key.defaultPrevented && target instanceof HTMLButtonElement) fireEvent.click(target);
}
const scrollTo = (top: number) =>
  act(async () => {
    log().scrollTop = top;
    fireEvent.scroll(log());
  });

test("a card says what, on what, where and why, in this order, and then has its buttons", async () => {
  const subject = `echo ok${" ".repeat(300)}; touch b.txt`;
  await mount([card(1, { ask: permission({ subject, folder: "/work/x", reason: "한 줄\n둘째 줄" }) })]);
  const drawn = log().querySelector('[data-request="r1"]')!;
  expect(within(drawn as HTMLElement).getByRole("heading", { level: 3 })).toHaveTextContent("명령을 실행하려고 합니다");
  const text = drawn.textContent!;
  const places = ["명령을", subject, "폴더: /work/x", "한 줄\n둘째 줄", "이번만 허용"].map((each) =>
    text.indexOf(each),
  );
  expect(places).not.toContain(-1);
  expect(places).toEqual([...places].sort((a, b) => a - b));
});

test("a plan that stands right before its request names it", async () => {
  const plan = (position: number) => rowOf(position, { kind: "plan", text: "1. 고친다" });
  const ask = permission({ action: "tool", subject: "1. 고친다" });
  await mount([plan(1), card(2, { ask }), card(3, { ask })], {}, chatTask("c", "closed"));
  const titles = [2, 3].map((position) => box(position)!.querySelector("h3")!.textContent);
  expect(titles).toEqual(["계획대로 시작하려고 합니다", "도구를 쓰려고 합니다"]);
  // A closed task is only read.
  expect(within(log()).queryByRole("button", { name: "거절" })).not.toBeInTheDocument();
});

test("a question names who asks", async () => {
  const ask: ChatAsk = { type: "question", asker: "맡긴 작업", text: "무슨 색?", fields: [] };
  await mount([card(1, { ask, answers: ["accept", "refuse"] })]);
  expect(screen.getByRole("heading", { level: 3 })).toHaveTextContent("질문에 답해 주세요");
  expect(screen.getByText("맡긴 작업의 질문")).toBeInTheDocument();
  expect(screen.getByText("무슨 색?")).toBeInTheDocument();
  expect(button("확인")).toBeInTheDocument();
});

test.each<[string, ChatAsk]>([
  ["nothing", permission({ subject: "" })],
  ["an edit without its change", changes(file(""))],
  ["a change that was cut", changes(file("+a", { leftOut: 2048 }))],
])("what offers a yes but shows %s can only be refused", async (_name, ask) => {
  const chat = await mount([card(1, { ask, answers: ["allowOnce", "allowChat", "refuse"] })]);
  expect(screen.getByText(REFUSES)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /허용/ })).not.toBeInTheDocument();
  await press(button("거절"));
  expect(chat.sent()).toHaveLength(1);
});

test("a_request_that_changes_in_place_counts_again", async () => {
  const chat = await mount([card(1, { ask: changes(file(plus(2001))) })]);
  await press(all()!);
  await later(600);
  allow().focus();
  await chat.push(card(1, { ask: changes(file(plus(2001, "새"))) }, "shown-new"));
  now += 10;
  await act(async () => enter());
  expect(chat.sent()).toHaveLength(0);
  expect(document.activeElement).toBe(box(1));
  // What was unfolded was the change of before.
  expect(screen.getByText(WAITS)).toBeInTheDocument();
  expect(log().textContent).not.toContain("새2001");
  await later(600);
  await press(allow());
  expect(chat.sent()).toHaveLength(0);
  await press(all()!);
  await later(600);
  await press(allow());
  expect(chat.sent()).toHaveLength(1);
  expect(chat.sent()[0]).toMatchObject({ params: { request: "r1", shown: "shown-new" } });
});

describe("a_long_change_is_read_before_it_is_allowed", () => {
  const hunk = (count: number) => `@@ -0,0 +1,${count} @@\n${plus(count)}`;
  test.each<[string, ChatFile[], string, string]>([
    ["2,001 lines", [file(plus(2001))], "모두 보기 (2001줄)", "줄2001"],
    ["5,001 lines of one part", [file(hunk(5001))], "모두 보기 (5002줄)", "줄5001"],
    [
      "2,001 lines of two files",
      [file(plus(1999)), file("+x\n+마지막", { path: "b.txt" })],
      "모두 보기 (2001줄)",
      "마지막",
    ],
  ])("%s", async (_name, list, name, last) => {
    const chat = await mount([card(1, { ask: changes(...list) })]);
    await later(600);
    // For every file its path is there from the start.
    for (const { path } of list) expect(log().textContent).toContain(path);
    expect(log().textContent).not.toContain(last);
    expect(screen.getByText(WAITS)).toBeInTheDocument();
    expectOff(allow());
    await press(allow());
    expect(chat.sent()).toHaveLength(0);
    expectOn(button("거절"));
    expect(all()).toHaveAccessibleName(name);
    // For a copy: the button says it on the screen.
    const rest = Number(/\d+/.exec(name)![0]) - 2000;
    const cut = `처음 2,000줄만 보입니다 · 나머지 ${rest.toLocaleString("ko")}줄`;
    expect(screen.getByText(cut)).not.toBeVisible();
    all()!.focus();
    await press(all()!);
    expect(screen.queryByText(cut)).not.toBeInTheDocument();
    expect(box(1)).toHaveFocus();
    expect(log().textContent).toContain(last);
    expect(screen.queryByText(WAITS)).not.toBeInTheDocument();
    expect(all()).not.toBeInTheDocument();
    // The buttons went down with it.
    await later(100);
    await press(allow());
    expect(chat.sent()).toHaveLength(0);
    await later(600);
    await press(allow());
    expect(chat.sent()).toHaveLength(1);
  });

  test("it can be refused at once", async () => {
    const chat = await mount([card(1, { ask: changes(file(plus(2001))) })]);
    await press(button("거절"));
    expect(chat.sent()).toHaveLength(1);
  });

  test.each<[string, ChatFile, string[]]>([
    ["no line of a place", file("+가\n-나"), ["가", "나"]],
    ["nothing but lines of a place", file("@@ -1 +1 @@ 첫째\n@@ rm -rf /"), ["첫째", "rm -rf /"]],
    ["a word of Git's where none belongs", file("\\ 숨은 말\n@@ -1 +1 @@\n-가\n+나"), ["숨은 말", "가", "나"]],
    ["an empty new file", file("", { change: { type: "add" } }), ["추가 a.txt", "빈 파일입니다"]],
    ["a deleted file", file("", { change: { type: "delete" } }), ["삭제 a.txt"]],
  ])("every line of a change with %s is there", async (_name, one, words) => {
    const chat = await mount([card(1, { ask: changes(one) })]);
    for (const each of words) expect(log().textContent).toContain(each);
    await later(600);
    await press(allow());
    expect(chat.sent()).toHaveLength(1);
  });

  // Where the parser reads less than there is.
  test.each<[string, string[]]>([
    ["a line before the first place", ["+touch 숨음", "@@ -1 +1 @@", "-가", "+나"]],
    ["a line without a mark", ["@@ -1,2 +1,2 @@", " 가", "표시 없음", "-나", "+다"]],
    ["more lines than its place says", ["@@ -1 +1 @@", "-가", "+나", "+다", " 라", "-마"]],
    [
      "a second file in it",
      ["@@ -1 +1 @@", "-가", "+나", "diff --git a/y b/y", "--- a/y", "+++ b/y", "@@ -1 +1 @@", "-다", "+라"],
    ],
    ["a second file before it", ["diff --git a/y b/y", "@@ -1 +1 @@", "-다", "+라"]],
    ["what Git says of a binary", ["Binary files a/x and b/x differ", "@@ -1 +1 @@", "-가", "+나"]],
    ["an empty line in it", ["@@ -1,3 +1,3 @@", " 가", "", "-나", "+다"]],
  ])("every line of a change with %s is there", async (_name, lines) => {
    await mount([card(1, { ask: changes(file(lines.join("\n"))) })]);
    const text = log().textContent!;
    let from = 0;
    for (const line of lines) {
      // The mark stands beside the line, or is part of it.
      const at = text.indexOf(/^[-+ ]/.test(line) ? line.slice(1) : line, from);
      expect(at, line).toBeGreaterThanOrEqual(from);
      from = at + 1;
    }
  });
});

test("an open request that no answer can name offers none", async () => {
  await mount([{ ...card(1), shown: null }]);
  expect(screen.getByText("이 요청에는 여기서 답할 수 없습니다.")).toBeInTheDocument();
  // The copy button of the row stands outside.
  const content = box(1)!.querySelector<HTMLElement>("[data-row-text]")!;
  expect(within(content).queryAllByRole("button")).toEqual([]);
});

test("an_allow_waits_visibly", async () => {
  await mount([card(1)]);
  expectOff(allow());
  // A refusal needs no wait.
  expectOn(button("거절"));
  // By the clock of the browser, not by a press.
  await waitFor(() => expectOn(allow()), { timeout: 3000 });
});

test("an_answer_that_did_not_arrive_opens_the_card_again", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await press(allow());
  expect(screen.getByText("답을 보내는 중…")).toBeInTheDocument();
  await chat.push(card(1, { state: answering }));
  expect(screen.getByText("답을 보내는 중…")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "거절" })).not.toBeInTheDocument();
  // Opened again by the daemon, and that without an answer to the press.
  await chat.push(card(1));
  expect(screen.getByText("답을 기다립니다")).toBeInTheDocument();
  await later(100);
  await press(allow());
  expect(chat.sent()).toHaveLength(1);
  await later(600);
  await press(allow());
  expect(chat.sent()).toHaveLength(2);
});

test("a row that changed after the answer was taken unlocks the card without another read", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await press(allow());
  await act(async () => chat.wire.reply("agents.respond", { rev: "3" }));
  await waitFor(() => expect(chat.wire.requests("agents.timeline").at(-1)).toMatchObject({ params: { limit: 1 } }));
  await act(async () => chat.wire.fail("agents.timeline"));
  expectOff(button("거절"));
  await chat.push(card(1, { ask: permission({ subject: "touch b.txt" }) }, "shown-new"));
  expectOn(button("거절"));
  await later(100);
  await press(allow());
  expect(chat.sent()).toHaveLength(1);
});

test("another_window_was_first", async () => {
  const chat = await mount([card(1)]);
  await later(600);
  await press(allow());
  await chat.refuse("agents.request_closed");
  await chat.reread(card(1, { state: refused }));
  expect(await screen.findByText("다른 창에서 이미 답했습니다")).toBeInTheDocument();
  expect(screen.getByText("거절함")).toBeInTheDocument();
  expect(screen.queryByText("이미 끝난 요청입니다")).not.toBeInTheDocument();
});

test("a_card_that_was_away_counts_again", async () => {
  const chat = await mount([card(1), ...answerRows(2, 60)]);
  await scrollTo(0);
  await waitFor(() => expect(allow()).toBeInTheDocument());
  await later(600);
  await scrollTo(4000);
  await waitFor(() => expect(box(1)).toBeNull());
  await later(600);
  await scrollTo(0);
  await waitFor(() => expect(allow()).toBeInTheDocument());
  await press(allow());
  await later(100);
  await press(allow());
  expect(chat.sent()).toHaveLength(0);
  await later(600);
  await press(allow());
  expect(chat.sent()).toHaveLength(1);
});

describe("the_answered_row_takes_the_focus", () => {
  test("from the button that goes, also when the next card is there", async () => {
    const chat = await mount([card(1), card(2)]);
    const refuse = within(box(1) as HTMLElement).getByRole("button", { name: "거절" });
    refuse.focus();
    await act(async () => enter());
    expect(chat.sent()).toHaveLength(1);
    await chat.push(card(1, { state: refused }));
    expect(refuse).not.toBeInTheDocument();
    expect(document.activeElement).toBe(box(1));
    expect(box(1)!.tagName).toBe("ARTICLE");
  });

  test("but not from the composer", async () => {
    const chat = await mount([card(1)]);
    const composer = screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
    composer.focus();
    await press(button("거절"));
    await chat.push(card(1, { state: refused }));
    expect(composer).toHaveFocus();
  });
});

describe("a_half_filled_question_is_kept", () => {
  const field = (name: string, over: Partial<ChatField> = {}): ChatField => ({
    name,
    label: name,
    kind: "text",
    options: [],
    preset: [],
    required: false,
    other: false,
    secret: false,
    ...over,
  });
  const fields = [field("이름"), field("색", { kind: "one", other: true, options: [{ value: "r", label: "빨강" }] })];
  const question = (list = fields, shown?: string) =>
    card(1, { ask: { type: "question", text: "?", fields: list }, answers: ["refuse"] }, shown);
  const type = (name: string, value: string) =>
    act(async () => void fireEvent.change(screen.getByLabelText(name), { target: { value } }));
  const away = async () => {
    await scrollTo(4000);
    await later(1);
  };

  test("while its row is off screen, until it changes or is over", async () => {
    const chat = await mount([question(), ...answerRows(2, 60)]);
    await scrollTo(0);
    await type("이름", "나");
    await type("색 직접 입력", "연두");
    await away();
    await waitFor(() => expect(box(1)).toBeNull());
    await scrollTo(0);
    await waitFor(() => expect(screen.getByLabelText("이름")).toHaveValue("나"));
    expect(screen.getByLabelText("색 직접 입력")).toHaveValue("연두");
    // Another question of the same names is not the one that was being answered.
    await chat.push(question(fields, "shown-new"));
    expect(screen.getByLabelText("이름")).toHaveValue("");
    await type("이름", "너");
    // Its tool has not taken the answer yet.
    await chat.push(card(1, { ...(question().body as Body), state: answering }));
    await chat.push(question(fields, "shown-new"));
    expect(screen.getByLabelText("이름")).toHaveValue("너");
    await chat.push(card(1, { state: { type: "gone" } }));
    expect([...openedOf("c").keys()].filter((key) => key.startsWith("1:"))).toEqual([]);
  });

  test("and a field that goes with its question leaves the keys in the list", async () => {
    const chat = await mount([question()]);
    const name = screen.getByLabelText("이름");
    name.focus();
    await chat.push(question(fields, "shown-new"));
    expect(name).not.toBeInTheDocument();
    expect(box(1)).toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await waitFor(() => expect(screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" })).toHaveFocus());
  });

  test("but nothing secret, whose row stays", async () => {
    await mount([question([field("이름"), field("열쇠", { secret: true })]), ...answerRows(2, 60)]);
    await scrollTo(0);
    await type("이름", "나");
    fireEvent.input(screen.getByLabelText("열쇠"), { target: { value: "s3cret-value" } });
    await away();
    expect(box(1)).toBeInTheDocument();
    expect(JSON.stringify([...openedOf("c")])).toContain("나");
    expect(JSON.stringify([...openedOf("c")])).not.toContain("s3cret-value");
  });

  test("and what has to be filled in says so", async () => {
    await mount([question([field("이름", { required: true }), field("색", { ...fields[1], required: true })])]);
    expect(screen.getAllByText("필수")).toHaveLength(2);
    expect(screen.getByRole("textbox", { name: "이름" })).toBeRequired();
  });
});

describe("what is asked scrolls in a low pane", () => {
  const LOOK = "끝까지 내려 본 뒤 허용할 수 있습니다.";
  const said = () => screen.queryByText(LOOK);
  let tell: (() => void)[] = [];
  beforeEach(() => {
    tell = [];
    const Sizes = window.ResizeObserver;
    window.ResizeObserver = class extends Sizes {
      constructor(private readonly changed: ResizeObserverCallback) {
        super(changed);
      }
      override observe(element: Element) {
        super.observe(element);
        if (element.closest("[data-asked]")) tell.push(() => this.changed([], this));
      }
    };
  });
  /** Of a command that is `content` high in a box of `height`. */
  async function low(height: number, content: number) {
    const chat = await mount([card(1)]);
    const area = log().querySelector<HTMLElement>("[data-asked]")!;
    let [top, held, all] = [0, height, content];
    area.style.overflowY = "auto";
    Object.defineProperties(area, {
      clientHeight: { get: () => held },
      scrollHeight: { get: () => Math.max(held, all) },
      scrollTop: { get: () => Math.min(top, Math.max(0, all - held)) },
    });
    const sized = async (next: number, of = all) => {
      [held, all] = [next, of];
      await act(async () => {
        for (const each of tell) each();
      });
    };
    const scroll = async (to: number) => {
      top = to;
      await act(async () => fireEvent.scroll(area));
    };
    await sized(height);
    await later(600);
    return { ...chat, area, sized, scroll, hide: (next: number) => void (held = next) };
  }

  test("nothing can be allowed before the end of it was in view, and everything refused", async () => {
    const chat = await low(60, 300);
    expect(said()).toBeInTheDocument();
    expectOff(allow());
    await press(allow());
    await chat.scroll(200);
    await later(600);
    expectOff(allow());
    await press(allow());
    expect(chat.sent()).toHaveLength(0);
    await press(button("거절"));
    expect(chat.sent()).toHaveLength(1);
  });

  test("the end was in view: it can be allowed, also after the reader went back up", async () => {
    const chat = await low(60, 300);
    await chat.scroll(239.5);
    expect(said()).not.toBeInTheDocument();
    // The buttons are new to the user again.
    expectOff(allow());
    await later(600);
    await chat.scroll(0);
    await waitFor(() => expectOn(allow()), { timeout: 3000 });
    await press(allow());
    expect(chat.sent()).toHaveLength(1);
  });

  test("it begins again when more of it is hidden", async () => {
    const chat = await low(60, 300);
    await chat.scroll(240);
    await chat.scroll(0);
    // A higher pane hides less.
    await chat.sized(100);
    expect(said()).not.toBeInTheDocument();
    await chat.sized(60);
    expect(said()).toBeInTheDocument();
    await chat.scroll(240);
    await chat.scroll(0);
    await chat.sized(60, 400);
    expect(said()).toBeInTheDocument();
    await later(600);
    await press(allow());
    expect(chat.sent()).toHaveLength(0);
  });

  test("the press looks for itself: nothing has told of the size yet", async () => {
    const chat = await low(300, 300);
    expect(said()).not.toBeInTheDocument();
    await waitFor(() => expectOn(allow()), { timeout: 3000 });
    chat.hide(60);
    await press(allow());
    expect(chat.sent()).toHaveLength(0);
    expect(said()).toBeInTheDocument();
  });

  test("the keyboard reaches it before the answers, only while it scrolls", async () => {
    const chat = await low(300, 300);
    expect(chat.area).not.toHaveAttribute("tabindex");
    await chat.sized(60);
    expect(chat.area).toHaveAttribute("tabindex", "0");
    expect(chat.area.compareDocumentPosition(allow())).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    chat.area.focus();
    // These go to its own ends, not to those of the conversation.
    for (const key of ["Home", "End"]) expect(fireEvent.keyDown(chat.area, { key })).toBe(true);
    await chat.sized(300);
    expect(chat.area).not.toHaveAttribute("tabindex");
    expect(box(1)).toHaveFocus();
  });
});

describe("the choices of a tool the user registered", () => {
  const options = [
    { value: "0", label: "Allow", refuses: false },
    { value: "1", label: "Ask the captain", refuses: false },
    { value: "2", label: "No, thanks", refuses: true },
  ];
  const named = (over: Partial<Body> = {}, shown?: string) => card(1, { answers: ["refuse"], options, ...over }, shown);
  const chosen = (value: string) => ({ type: "fields", fields: [{ name: "option", values: [value] }] });
  /** Without the [복사] every row has. */
  const names = (position: number) =>
    within(box(position) as HTMLElement)
      .getAllByRole("button")
      .map((each) => each.textContent)
      .filter((name) => name !== "복사");
  const LINE = "이 단추의 말은 도구가 정했습니다. 거절이라고 밝히지 않은 것은 계속 허용하는 것일 수 있습니다.";
  const theirs = () => within(screen.getByRole("group", { name: LINE }));
  /** The one outside of the tool's own. */
  const ours = () => {
    const [button, ...more] = screen
      .getAllByRole("button", { name: "거절" })
      .filter((each) => !theirs().queryAllByRole("button").includes(each));
    expect(more).toHaveLength(0);
    return button!;
  };

  test("have the tool's own words, and the one that is pressed is sent", async () => {
    const chat = await mount([named()]);
    expect(names(1)).toEqual(["Allow", "Ask the captain", "No, thanks", "거절"]);
    expect(
      theirs()
        .getAllByRole("button")
        .map((each) => each.textContent),
    ).toEqual(["Allow", "Ask the captain", "No, thanks"]);
    await later(600);
    await press(button("Ask the captain"));
    expect(chat.sent()[0]).toMatchObject({ params: { request: "r1", answer: chosen("1") } });
  });

  test("allow nothing before all of the change is shown, and refuse at once", async () => {
    const chat = await mount([named({ ask: changes(file(plus(2001))) })]);
    await later(600);
    expectOff(button("Allow"));
    await press(button("Ask the captain"));
    expect(chat.sent()).toHaveLength(0);
    expectOn(button("No, thanks"));
    await press(button("No, thanks"));
    expect(chat.sent()[0]).toMatchObject({ params: { answer: chosen("2") } });
  });

  test("never pass for our refusal", async () => {
    const chat = await mount([named({ options: [{ value: "0", label: "거절", refuses: false }] })]);
    const theirOwn = theirs().getByRole("button", { name: "거절" });
    // Held back like any other yes; ours refuses at once.
    await press(theirOwn);
    expect(chat.sent()).toHaveLength(0);
    await press(ours());
    expect(chat.sent()[0]).toMatchObject({ params: { answer: { type: "choice", choice: "refuse" } } });
  });

  test("leave a refusal for this once beside one that lasts", async () => {
    const chat = await mount([named({ options: [options[0]!, { value: "1", label: "Never", refuses: true }] })]);
    expect(names(1)).toEqual(["Allow", "Never", "거절"]);
    await press(ours());
    expect(chat.sent()[0]).toMatchObject({ params: { answer: { type: "choice", choice: "refuse" } } });
  });

  test("are two where two have the same words", async () => {
    const twins = ["0", "1"].map((value) => ({ value, label: "Allow", refuses: false }));
    const chat = await mount([named({ options: twins })]);
    await later(600);
    const [, second] = theirs().getAllByRole("button", { name: "Allow" });
    await press(second!);
    expect(chat.sent()[0]).toMatchObject({ params: { answer: chosen("1") } });
  });

  test("are not there where not all can be shown, nor for another tool", async () => {
    await mount([card(1, { answers: ["refuse"], options, ask: permission({ subject: "" }) }), card(2)]);
    expect(names(1)).toEqual(["거절"]);
    expect(names(2)).toEqual(["이번만 허용", "거절"]);
    expect(screen.queryByText(LINE)).toBeNull();
  });

  test("are named as the tool's once one was chosen", async () => {
    const answered = (value: string): RequestState => ({
      type: "answered",
      answer: chosen(value) as Extract<RequestState, { type: "answered" }>["answer"],
    });
    await mount([
      named({ state: answered("1") }),
      card(2, { answers: ["refuse"], options, state: answered("2") }),
      card(3, { answers: ["refuse"], options, state: refused }),
    ]);
    const lines = [
      "도구의 단추로 답함: Ask the captain (거절이라고 밝히지 않은 답)",
      "도구의 단추로 거절함: No, thanks",
      "거절함",
    ];
    for (const [at, line] of lines.entries())
      expect(within(box(at + 1) as HTMLElement).getByText(line)).toBeInTheDocument();
  });
});
