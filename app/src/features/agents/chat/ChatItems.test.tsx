import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatItemBody, ChatTimeline, ItemStatus, RequestState, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { ChatItems, useListedChat } from "./ChatItems";
import * as words from "./chatText";

vi.mock("./chatText", async (original) => {
  const actual = await original<typeof words>();
  return { ...actual, openTail: vi.fn(actual.openTail), noticeText: vi.fn(actual.noticeText) };
});

const ROW = 50;
const VIEW = 200;
const FOLD = 300;
const offsets = new WeakMap<Element, number>();
// Off unless a test is about folds: walking every row for every row is too slow for 400 of them.
let measureFolds = false;
const folds = (el: Element) =>
  measureFolds ? [...el.getElementsByTagName("details")].filter((fold) => fold.open) : [];
const height = (el: Element) => ROW + folds(el).length * FOLD;
/** What the rows before `el` take; all of them without one. The positions of the rows of a test follow on. */
const above = (log: Element, el?: Element) => {
  const [first, second] = [log.children[0] as HTMLElement | undefined, log.children[1] as HTMLElement | undefined];
  // The one child that is no row stands first: [앞 내용 더 보기] or a note.
  const lead = first?.dataset.position === undefined ? 1 : 0;
  const from = Number((lead ? second : first)?.dataset.position);
  const place = (el as HTMLElement | undefined)?.dataset.position;
  const count = !el ? log.childElementCount : place === undefined ? 0 : Number(place) - from + lead;
  const open = folds(log).filter(
    (fold) => !el || (!el.contains(fold) && el.compareDocumentPosition(fold) & Node.DOCUMENT_POSITION_PRECEDING),
  );
  return count * ROW + open.length * FOLD;
};
beforeEach(() => {
  measureFolds = false;
  // jsdom lays nothing out: every child of the log is one row of 50px, and more with an open fold.
  const stubs: PropertyDescriptorMap = {
    offsetTop: {
      configurable: true,
      get(this: Element) {
        return above(this.parentElement!, this);
      },
    },
    offsetHeight: {
      configurable: true,
      get(this: Element) {
        return height(this);
      },
    },
  };
  Object.defineProperties(HTMLElement.prototype, stubs);
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(VIEW);
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(function (this: Element) {
    return above(this);
  });
  vi.spyOn(Element.prototype, "scrollTop", "get").mockImplementation(function (this: Element) {
    return offsets.get(this) ?? 0;
  });
  vi.spyOn(Element.prototype, "scrollTop", "set").mockImplementation(function (this: Element, value: number) {
    offsets.set(this, Math.max(0, Math.min(value, this.scrollHeight - this.clientHeight)));
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  Reflect.deleteProperty(HTMLElement.prototype, "offsetTop");
  Reflect.deleteProperty(HTMLElement.prototype, "offsetHeight");
});

const row = (position: number, body: ChatItemBody, over: Partial<TimelineItem> = {}): TimelineItem => ({
  position,
  atMs: position,
  turn: null,
  open: false,
  body,
  part: 0,
  shown: null,
  ...over,
});
const answer = (position: number, text = `r${position}`) => row(position, { kind: "answer", text, questions: [] });
const answers = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => answer(from + i));
const page = (items: TimelineItem[], change: number, more = false): ChatTimeline => ({ items, change, more });
const output = (text = "", leftOut = 0) => ({ text, leftOut });
const request = (position: number, state: RequestState = { type: "open" }) =>
  row(
    position,
    {
      kind: "request",
      id: "q",
      ask: { type: "permission", action: "command", subject: "rm -rf build", files: [] },
      answers: ["allowOnce", "refuse"],
      complete: true,
      state,
    },
    { open: state.type === "open" || state.type === "answering" },
  );

let held: ReturnType<typeof useListedChat>;
function Harness() {
  held = useListedChat("a");
  return <ChatItems chat={held} workdir="/work" />;
}
async function mount(first?: ChatTimeline) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <Harness />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  const reply = (result: ChatTimeline) => act(async () => wire.reply("agents.timeline", result));
  if (first) await reply(first);
  const notice = (change: number, live: { position: number; part: number; text: string }[] = []) => {
    const sub = wire.sent.filter((m) => m.topic === "agents.timeline_changed").at(-1)!;
    wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { id: "a", change, head: 0, live } });
  };
  /** A change notice and the answer to the read it asks for. */
  let change = first?.change ?? 0;
  const push = async (...items: TimelineItem[]) => {
    const reads = wire.requests("agents.timeline").length;
    await act(async () => notice(++change));
    await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(reads + 1));
    await reply(page(items, change));
  };
  const log = () => screen.getByRole("log", { name: "대화" });
  const rows = () => [...log().querySelectorAll<HTMLElement>("[data-position]")];
  const scrollTo = (top: number) => {
    log().scrollTop = top;
    fireEvent.scroll(log());
  };
  return { wire, reply, notice, push, log, rows, scrollTo };
}
const shown = (body: ChatItemBody, over: Partial<TimelineItem> = {}) => mount(page([row(1, body, over)], 1));
const text = () => screen.getByRole("log").textContent ?? "";
const summary = (name: string) => screen.getByText(name, { selector: "summary" }).closest("details")!;

test("a user's instruction is named 나", async () => {
  await shown({ kind: "user", text: "고쳐 줘\n지금" });
  expect(screen.getByText("나")).toBeInTheDocument();
  expect(text()).toContain("고쳐 줘\n지금");
});

test("an answer lists the choices of its questions as text", async () => {
  await shown({
    kind: "answer",
    text: "어느 쪽일까요?",
    questions: [
      {
        name: "side",
        label: "방향",
        kind: "one",
        options: [
          { value: "l", label: "왼쪽" },
          { value: "r", label: "오른쪽" },
        ],
        preset: [],
        required: true,
        other: false,
        secret: false,
      },
    ],
  });
  expect(text()).toContain("어느 쪽일까요?");
  expect(text()).toContain("방향: 왼쪽, 오른쪽");
});

test("thinking is folded and a plan is unfolded", async () => {
  await mount(page([row(1, { kind: "thinking", text: "살펴본다" }), row(2, { kind: "plan", text: "1. 고친다" })], 1));
  expect(summary("생각")).not.toHaveAttribute("open");
  expect(summary("계획")).toHaveAttribute("open");
  expect(summary("생각")).toHaveTextContent("살펴본다");
  expect(summary("계획")).toHaveTextContent("1. 고친다");
});

test("a command shows its folder, state, failing code and folded output", async () => {
  await shown({
    kind: "command",
    command: "pnpm test",
    folder: "/other",
    output: output("1 failed", 3000),
    exitCode: 1,
    status: "failed",
  });
  expect(screen.getByText("$ pnpm test")).toBeInTheDocument();
  expect(text()).toContain("/other");
  expect(screen.getByText("실패")).toBeInTheDocument();
  expect(screen.getByText("종료 코드 1")).toBeInTheDocument();
  expect(summary("출력")).not.toHaveAttribute("open");
  expect(summary("출력")).toHaveTextContent("1 failed");
  expect(text()).toContain("가운데 3KB를 줄였습니다");
});

test("a command in the task's folder that ended well names neither", async () => {
  await shown({ kind: "command", command: "ls", folder: "/work", output: output(), exitCode: 0, status: "done" });
  expect(text()).not.toContain("/work");
  expect(text()).not.toContain("종료 코드");
  expect(screen.queryByText("출력", { selector: "summary" })).not.toBeInTheDocument();
});

test("files show what becomes of each, its change and the ones left out", async () => {
  const file = (path: string, change: "add" | "write") => ({ path, change: { type: change }, diff: "+x", leftOut: 0 });
  await shown({
    kind: "files",
    files: [
      file("a.ts", "add"),
      file("b.ts", "write"),
      { path: "c.ts", change: { type: "move", to: "d.ts" }, diff: "", leftOut: 0 },
    ],
    more: 2,
    status: "done",
  });
  for (const line of ["추가 a.ts", "쓰기 b.ts", "이동 → d.ts c.ts", "외 2개", "완료"]) expect(text()).toContain(line);
  const folded = screen.getAllByText("변경 내용", { selector: "summary" });
  expect(folded).toHaveLength(2);
  expect(folded[0]?.closest("details")).not.toHaveAttribute("open");
});

test("a tool shows its server, state, input and output", async () => {
  await mount(
    page(
      [
        row(1, { kind: "tool", server: "devbox", name: "logs", input: "{}", output: output("줄"), status: "refused" }),
        row(2, { kind: "tool", name: "search", input: "q", output: output(), status: "stopped" }),
      ],
      1,
    ),
  );
  expect(screen.getByText("devbox · logs")).toBeInTheDocument();
  expect(screen.getByText("search")).toBeInTheDocument();
  expect(screen.getByText("거절됨")).toBeInTheDocument();
  expect(screen.getByText("중단됨")).toBeInTheDocument();
  expect(screen.getAllByText("입력", { selector: "summary" })[0]?.closest("details")).toHaveTextContent("{}");
  expect(summary("출력")).toHaveTextContent("줄");
});

test.each<[RequestState, string]>([
  [{ type: "open" }, "답을 기다립니다"],
  [{ type: "answering", answer: { type: "choice", choice: "allowOnce" } }, "답을 보내는 중…"],
  [{ type: "answered", answer: { type: "choice", choice: "allowOnce" } }, "허용함"],
  [{ type: "answered", answer: { type: "choice", choice: "allowChat" } }, "이 대화에서 계속 허용함"],
  [{ type: "answered", answer: { type: "choice", choice: "refuse" } }, "거절함"],
  [{ type: "answered", answer: { type: "choice", choice: "refuseAndStop" } }, "거절함"],
  [{ type: "answered", answer: { type: "choice", choice: "accept" } }, "답함"],
  [{ type: "answered", answer: { type: "fields", fields: [] } }, "답함"],
  [{ type: "gone" }, "답하지 않고 끝난 요청입니다"],
])("a request in state %o says %s", async (state, line) => {
  await mount(page([request(1, state)], 1));
  expect(screen.getByText(line)).toBeInTheDocument();
  expect(text()).toContain("rm -rf build");
});

test("a permission names its folder, reason and files, and a question its fields", async () => {
  await mount(
    page(
      [
        row(1, {
          kind: "request",
          id: "p",
          ask: {
            type: "permission",
            action: "files",
            subject: "파일 변경",
            folder: "/elsewhere",
            reason: "설정을 고칩니다",
            files: [{ path: "x.toml", change: { type: "edit" }, diff: "-a", leftOut: 0 }],
          },
          answers: ["allowOnce"],
          complete: true,
          state: { type: "gone" },
        }),
        row(2, {
          kind: "request",
          id: "f",
          ask: {
            type: "question",
            text: "알려 주세요",
            fields: [
              {
                name: "n",
                label: "이름",
                kind: "text",
                options: [],
                preset: [],
                required: true,
                other: false,
                secret: false,
              },
            ],
          },
          answers: ["accept"],
          complete: true,
          state: { type: "open" },
        }),
      ],
      1,
    ),
  );
  for (const line of ["파일 변경", "/elsewhere", "설정을 고칩니다", "수정 x.toml", "알려 주세요", "이름"])
    expect(text()).toContain(line);
});

test.each<[ItemStatus, string]>([
  ["running", "문맥을 압축하는 중…"],
  ["done", "문맥을 압축했습니다"],
  ["failed", "문맥을 압축하지 못했습니다"],
  ["refused", "문맥을 압축하지 못했습니다"],
  ["stopped", "문맥 압축을 중단했습니다"],
])("a compaction that is %s says so", async (status, line) => {
  await shown({ kind: "compaction", status });
  expect(screen.getByText(line)).toBeInTheDocument();
});

test("a preparation shows its state, code and unfolded output", async () => {
  await shown({ kind: "preparation", output: output("installing"), exitCode: 0, status: "done" });
  expect(screen.getByText("준비 명령")).toBeInTheDocument();
  expect(screen.getByText("완료")).toBeInTheDocument();
  expect(screen.getByText("종료 코드 0")).toBeInTheDocument();
  expect(summary("출력")).toHaveAttribute("open");
});

test("a notice and a hidden item are worded", async () => {
  await mount(
    page(
      [
        row(1, { kind: "notice", level: "warning", code: "turnStopped", text: "" }),
        row(2, { kind: "hidden", name: "web_search" }),
      ],
      1,
    ),
  );
  expect(screen.getByText("답변을 중단했습니다")).toBeInTheDocument();
  expect(screen.getByText("표시하지 않는 항목: web_search")).toBeInTheDocument();
});

test("markup and links of a tool are characters", async () => {
  const hostile = '<img src=x onerror="alert(1)"> [글](javascript:alert(1))';
  await mount(
    page(
      [answer(1, hostile), row(2, { kind: "command", command: hostile, output: output(hostile), status: "done" })],
      1,
    ),
  );
  expect(text()).toContain(hostile);
  expect(screen.getByRole("log").querySelectorAll("img, a")).toHaveLength(0);
});

test("a hidden character stays written as the daemon wrote it", async () => {
  const subject = "rm \\u{202e}txt.sh";
  await mount(
    page(
      [
        row(1, {
          kind: "request",
          id: "q",
          ask: { type: "permission", action: "command", subject, files: [] },
          answers: ["refuse"],
          complete: true,
          state: { type: "open" },
        }),
        row(2, { kind: "command", command: subject, output: output(), status: "done" }),
      ],
      1,
    ),
  );
  expect(screen.getByText(subject)).toBeInTheDocument();
  expect(screen.getByText(`$ ${subject}`)).toBeInTheDocument();
  expect(text()).not.toContain("\u202e");
});

test("loading, empty and a failed read with a way to read again", async () => {
  const chat = await mount();
  expect(screen.getByText("대화를 불러오는 중…")).toBeInTheDocument();
  await act(async () => chat.wire.fail("agents.timeline"));
  await screen.findByRole("button", { name: "다시 확인" });
  expect(screen.queryByText("아직 주고받은 내용이 없습니다")).not.toBeInTheDocument();
  await act(async () => screen.getByRole("button", { name: "다시 확인" }).click());
  await chat.reply(page([], 0));
  expect(screen.getByText("아직 주고받은 내용이 없습니다")).toBeInTheDocument();
});

test("the log is not read aloud piece by piece", async () => {
  const chat = await mount(page([answer(1)], 1));
  expect(chat.log()).toHaveAttribute("aria-live", "off");
});

test("the list follows the end, and does not move while the reader looks above", async () => {
  const chat = await mount(page(answers(1, 10), 1));
  expect(chat.log().scrollTop).toBe(10 * ROW - VIEW);
  await chat.push(answer(11));
  expect(chat.log().scrollTop).toBe(11 * ROW - VIEW);
  // Within 24px of the end is still the end.
  chat.scrollTo(11 * ROW - VIEW - 20);
  await chat.push(answer(12));
  expect(chat.log().scrollTop).toBe(12 * ROW - VIEW);
  chat.scrollTo(100);
  await chat.push(answer(13), answer(14));
  expect(chat.rows()).toHaveLength(14);
  expect(chat.log().scrollTop).toBe(100);
});

test("older rows leave the line being read where it was", async () => {
  const chat = await mount(page(answers(101, 110), 1, true));
  chat.scrollTo(0);
  await act(async () => screen.getByRole("button", { name: "앞 내용 더 보기" }).click());
  await chat.reply(page(answers(91, 100), 1, true));
  expect(chat.log().scrollTop).toBe(10 * ROW);
});

test("the 301st row lets the first go, which can be read again", async () => {
  const chat = await mount(page(answers(1, 300), 1));
  expect(screen.queryByRole("button", { name: "앞 내용 더 보기" })).not.toBeInTheDocument();
  await chat.push(answer(301));
  expect(chat.rows()).toHaveLength(300);
  expect(screen.getByRole("button", { name: "앞 내용 더 보기" })).toBeInTheDocument();
});

test("rows read for a place stay while the reader is taken there", async () => {
  const chat = await mount(page(answers(101, 400), 1, true));
  let found: Promise<boolean> | undefined;
  await act(async () => {
    found = held.view.load(50);
  });
  await chat.reply(page(answers(1, 100), 1));
  expect(await found).toBe(true);
  const top = chat.log().scrollTop;
  await chat.push(answer(401));
  expect(chat.rows()).toHaveLength(401);
  expect(chat.log().scrollTop).toBe(top);
  // Back at the end, the list follows again and lets the oldest go.
  chat.scrollTo(401 * ROW);
  await chat.push(answer(402));
  expect(chat.rows()).toHaveLength(300);
});

test("the_list_waits_at_an_open_card", async () => {
  const chat = await mount(page(answers(1, 10), 1));
  await chat.push(request(11));
  const held = chat.log().scrollTop;
  expect(held).toBe(11 * ROW - VIEW);
  for (let position = 12; position <= 21; position++) await chat.push(answer(position));
  expect(chat.log().scrollTop).toBe(held);
  // An answer on its way still leaves the card there.
  await chat.push(request(11, { type: "answering", answer: { type: "choice", choice: "refuse" } }));
  expect(chat.log().scrollTop).toBe(held);
  await chat.push(request(11, { type: "answered", answer: { type: "choice", choice: "refuse" } }));
  expect(chat.log().scrollTop).toBe(21 * ROW - VIEW);
});

test("a card that arrives with many rows after it is stopped at, and one read past does not call back", async () => {
  const chat = await mount(page(answers(1, 10), 1));
  await chat.push(request(11), ...answers(12, 21));
  expect(chat.log().scrollTop).toBe(10 * ROW);
  chat.scrollTo(21 * ROW - VIEW);
  await chat.push(answer(22));
  expect(chat.log().scrollTop).toBe(22 * ROW - VIEW);
});

test("a_flood_draws_only_its_end", async () => {
  const closed = row(1, { kind: "notice", level: "info", code: "turnStopped", text: "" });
  const chat = await mount(page([closed, row(2, { kind: "answer", text: "", questions: [] }, { open: true })], 1));
  const piece = `${"x".repeat(1023)}\n`.repeat(16);
  const draws = vi.mocked(words.openTail);
  draws.mockClear();
  // A closed row words its notice on every draw, so this counts its draws.
  const still = vi.mocked(words.noticeText);
  still.mockClear();
  for (let part = 1; part <= 64; part++) {
    await act(async () => chat.notice(1, [{ position: 2, part, text: piece }]));
    await act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));
  }
  expect(draws.mock.calls.length).toBeGreaterThan(0);
  expect(draws.mock.calls.length).toBeLessThanOrEqual(64);
  expect(still).not.toHaveBeenCalled();
  const body = () => (chat.rows()[1]!.textContent ?? "").replace("앞부분은 끝난 뒤에 보입니다", "");
  expect(body().length).toBeLessThanOrEqual(words.TAIL);
  expect(body().startsWith("x".repeat(1023))).toBe(true);
  expect(screen.getByText("앞부분은 끝난 뒤에 보입니다")).toBeInTheDocument();
  await chat.push(answer(2, piece.repeat(64)));
  expect(body()).toHaveLength(1024 * 1024);
  expect(screen.queryByText("앞부분은 끝난 뒤에 보입니다")).not.toBeInTheDocument();
});

const ran = (position: number) =>
  row(position, { kind: "command", command: "ls", output: output("a\nb"), status: "done" });
/** A reader's press on the heading of a fold; `toggle` follows in a later task. */
async function press(name: string) {
  measureFolds = true;
  const fold = summary(name);
  const was = fold.open;
  await act(async () => {
    fireEvent.click(within(fold).getByText(name));
    await new Promise((done) => setTimeout(done, 0));
  });
  expect(fold.open).toBe(!was);
}

test("a fold opened at the end is read where it is, and closed again the end is followed", async () => {
  const chat = await mount(page([...answers(1, 9), ran(10)], 1));
  const top = chat.log().scrollTop;
  await press("출력");
  await chat.push(answer(11));
  expect(chat.log().scrollTop).toBe(top);
  cleanup();

  const again = await mount(page([...answers(1, 9), ran(10)], 1));
  await press("출력");
  await press("출력");
  await again.push(answer(11));
  expect(again.log().scrollTop).toBe(11 * ROW - VIEW);
});

test("a fold that is open from the start does not stop the list at a card", async () => {
  measureFolds = true;
  const chat = await mount(page(answers(1, 10), 1));
  await chat.push(request(11), row(12, { kind: "plan", text: "1" }), ...answers(13, 20));
  await act(() => new Promise((done) => setTimeout(done, 0)));
  await chat.push(request(11, { type: "gone" }));
  expect(chat.log().scrollTop).toBe(19 * ROW + (ROW + FOLD) - VIEW);
});

test("the scroll of the list's own move is not taken for the reader's", async () => {
  const chat = await mount(page(answers(1, 10), 1));
  await chat.push(request(11), ...answers(12, 21));
  fireEvent.scroll(chat.log());
  await chat.push(request(11, { type: "gone" }));
  expect(chat.log().scrollTop).toBe(21 * ROW - VIEW);
});

test("two questions of one name are two lines", async () => {
  const errors = vi.spyOn(console, "error").mockImplementation(() => {});
  const field = (label: string) => ({
    name: "q",
    label,
    kind: "text" as const,
    options: [],
    preset: [],
    required: false,
    other: false,
    secret: false,
  });
  const fields = [field("하나"), field("둘")];
  await mount(
    page(
      [
        row(1, { kind: "answer", text: "", questions: fields }),
        row(2, {
          kind: "request",
          id: "q",
          ask: { type: "question", text: "?", fields },
          answers: [],
          complete: true,
          state: { type: "gone" },
        }),
      ],
      1,
    ),
  );
  expect(screen.getAllByText("하나")).toHaveLength(2);
  expect(errors).not.toHaveBeenCalled();
});

test("a row asked for is scrolled to", async () => {
  const chat = await mount(page(answers(1, 20), 1));
  expect(chat.log().scrollTop).toBe(20 * ROW - VIEW);
  await act(() => held.show(3));
  expect(chat.log().scrollTop).toBe(2 * ROW);
});
