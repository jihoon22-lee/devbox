import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import type { ChatField, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import buttonStyles from "../../../ui/Button.module.css";
import { PaneContext } from "../../../workbench/pane";
import { ProjectWire } from "../../projects/test-wire";
import { usePreferences } from "../../settings/preferences";
import { useDrafts } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { openedOf } from "./opened";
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
  openedOf("c").clear();
  vi.spyOn(performance, "now").mockImplementation(() => now);
  place = fakeLayout();
  sizedList({ width: 800, height: 600, row: 100 });
  useDrafts.setState({ text: {}, revisions: {} });
  usePreferences.setState({ enterSends: false });
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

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
const colors = [
  { value: "red", label: "빨강" },
  { value: "blue", label: "파랑" },
];
const row = (position: number, body: TimelineItem["body"], shown: string | null = null): TimelineItem => ({
  position,
  atMs: position,
  turn: null,
  open: shown !== null,
  body,
  part: 0,
  shown,
});
const question = (fields: ChatField[]) =>
  row(
    1,
    {
      kind: "request",
      id: "r1",
      ask: { type: "question", text: "골라 주세요", fields },
      answers: ["refuse"],
      complete: true,
      state: { type: "open" },
    },
    "s1",
  );
const asked = (position: number, fields: ChatField[]) =>
  row(position, { kind: "answer", text: `답 ${position}`, questions: fields });

async function mount(items: TimelineItem[], around: (tab: ReactNode) => ReactNode = (tab) => tab) {
  const wire = new ProjectWire();
  const view = render(<RpcProvider client={wire.client}>{around(<ChatTab task={chatTask("c")} />)}</RpcProvider>);
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => wire.reply("agents.timeline", { items, change: 1, more: false }));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => wire.reply("agents.conversation", conversation("c")));
  // React Query tells its readers in a later task.
  await act(() => new Promise((done) => setTimeout(done, 10)));
  await later(600);
  return { wire, view, sent: () => wire.requests("agents.respond") };
}
const send = () => screen.getByRole("button", { name: "답 보내기" });
const type = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });
const everything = () =>
  Object.keys(localStorage)
    .map((key) => localStorage.getItem(key))
    .join();

test("an_enter_in_a_field_sends_nothing", async () => {
  const chat = await mount([question([field("이름")])]);
  // Nothing in a card looks like the way forward: that would urge the user to allow it.
  expect(send()).not.toHaveClass(buttonStyles.primary as string);
  type("이름", "한글");
  const input = screen.getByLabelText("이름");
  expect(input.closest("form")).toBeNull();
  await act(async () => fireEvent.keyDown(input, { key: "Enter" }));
  await act(async () => fireEvent.keyDown(input, { key: "Enter", isComposing: true }));
  expect(chat.sent()).toHaveLength(0);
  await act(async () => fireEvent.click(send()));
  expect(chat.sent()).toHaveLength(1);
  expect(chat.sent()[0]).toMatchObject({
    params: { request: "r1", shown: "s1", answer: { type: "fields", fields: [{ name: "이름", values: ["한글"] }] } },
  });
});

describe("a field of several lines", () => {
  const lines = (over: Partial<ChatField> = {}) =>
    question([field("memo", { label: "메모", multiline: true, ...over })]);
  const box = () => screen.getByLabelText<HTMLTextAreaElement>(/^메모/);
  const write = (value: string) => fireEvent.change(box(), { target: { value } });
  const press = (over: object = {}) => act(async () => fireEvent.keyDown(box(), { key: "Enter", ...over }));

  test("keeps its lines, from the tool and back", async () => {
    const chat = await mount([lines({ preset: ["첫 줄\n둘째 줄"] })]);
    expect(box().tagName).toBe("TEXTAREA");
    expect(box()).toHaveValue("첫 줄\n둘째 줄");
    write("첫 줄\n둘째 줄\n셋째 줄");
    await act(async () => fireEvent.click(send()));
    expect(chat.sent()[0]).toMatchObject({
      params: { answer: { fields: [{ name: "memo", values: ["첫 줄\n둘째 줄\n셋째 줄"] }] } },
    });
  });

  test("Enter breaks the line, also where it sends an instruction, and Ctrl+Enter sends", async () => {
    usePreferences.setState({ enterSends: true });
    const chat = await mount([lines()]);
    write("한 줄");
    // The browser puts the line in: nothing keeps it from that.
    expect(fireEvent.keyDown(box(), { key: "Enter" })).toBe(true);
    fireEvent.keyUp(box(), { key: "Enter" });
    expect(chat.sent()).toHaveLength(0);
    await press({ ctrlKey: true });
    expect(chat.sent()).toHaveLength(1);
    expect(screen.getByText("Enter 줄바꿈, Ctrl+Enter 답 보내기")).toBeVisible();
  });

  test("Ctrl+Enter in the middle of a syllable sends it whole", async () => {
    const chat = await mount([lines()]);
    fireEvent.compositionStart(box());
    write("한");
    await press({ ctrlKey: true, isComposing: true, keyCode: 229 });
    expect(chat.sent()).toHaveLength(0);
    write("한글");
    fireEvent.compositionEnd(box());
    await waitFor(() => expect(chat.sent()).toHaveLength(1));
    expect(chat.sent()[0]).toMatchObject({ params: { answer: { fields: [{ values: ["한글"] }] } } });
  });

  test("Ctrl+Enter sends nothing that the button would not", async () => {
    // Its own name: what was written in "memo" is kept.
    const chat = await mount([lines({ name: "must", required: true })]);
    expect(box()).toHaveValue("");
    await press({ ctrlKey: true });
    fireEvent.keyUp(box(), { key: "Enter" });
    expect(chat.sent()).toHaveLength(0);
    write("답");
    // Too soon after the button has moved.
    place.y += 40;
    await press({ ctrlKey: true });
    fireEvent.keyUp(box(), { key: "Enter" });
    expect(chat.sent()).toHaveLength(0);
    await later(600);
    await press({ ctrlKey: true });
    expect(chat.sent()).toHaveLength(1);
  });

  test("a secret one stays hidden", async () => {
    await mount([lines({ secret: true })]);
    expect(box()).toHaveAttribute("type", "password");
  });
});

test("every kind of field is answered, with a required one first", async () => {
  const chat = await mount([
    question([
      field("one", { kind: "one", options: colors, other: true, required: true, label: "하나" }),
      field("many", { kind: "many", options: colors, preset: ["blue"], label: "여럿" }),
      field("n", { kind: "number", label: "수" }),
      field("d", { kind: "date", label: "날" }),
    ]),
  ]);
  expect(send()).toHaveAttribute("aria-disabled", "true");
  await act(async () => fireEvent.click(send()));
  expect(chat.sent()).toHaveLength(0);
  const lacking = screen.getByText("하나 칸을 채우세요.");
  expect(lacking).toBeVisible();
  fireEvent.click(screen.getAllByRole("radio", { name: "빨강" })[0]!);
  type("하나 직접 입력", "연두");
  expect(screen.getByRole("radio", { name: "빨강" })).not.toBeChecked();
  expect(screen.getByRole("checkbox", { name: "파랑" })).toBeChecked();
  fireEvent.click(screen.getByRole("checkbox", { name: "빨강" }));
  type("수", "3");
  type("날", "2026-12-24");
  // The line keeps its height, so that [답 보내기] stays under the pointer.
  expect(lacking).toBeInTheDocument();
  expect(lacking).not.toBeVisible();
  await act(async () => fireEvent.click(send()));
  expect(chat.sent()[0]).toMatchObject({
    params: {
      answer: {
        fields: [
          { name: "one", values: ["연두"] },
          { name: "many", values: ["blue", "red"] },
          { name: "n", values: ["3"] },
          { name: "d", values: ["2026-12-24"] },
        ],
      },
    },
  });
});

test("a refused answer marks its field and keeps what was typed", async () => {
  const chat = await mount([question([field("a", { label: "가" }), field("b", { label: "나" })])]);
  type("나", "x");
  await act(async () => fireEvent.click(send()));
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.sent()[0]!.id,
      error: { code: "agents.answer_invalid", detail: { field: "b" } },
    }),
  );
  await waitFor(() => expect(chat.wire.requests("agents.timeline").at(-1)).toMatchObject({ params: { limit: 1 } }));
  await act(async () =>
    chat.wire.reply("agents.timeline", {
      items: [question([field("a", { label: "가" }), field("b", { label: "나" })])],
      change: 1,
      more: false,
    }),
  );
  expect(screen.getByLabelText("나")).toHaveAttribute("aria-invalid", "true");
  expect(screen.getByLabelText("가")).not.toHaveAttribute("aria-invalid", "true");
  expect(screen.getByLabelText("나")).toHaveValue("x");
  expect(screen.getByRole("alert")).toHaveTextContent("답을 보내지 못했습니다");
  // Unlocked: it takes a press again once it has stood. Its look waits for that too, on a real clock.
  await later(600);
  await act(async () => fireEvent.click(send()));
  expect(chat.sent()).toHaveLength(2);
});

test("a secret is kept nowhere while the rest is kept for the pane", async () => {
  const fields = [field("who", { label: "누구" }), field("key", { secret: true, label: "열쇠" })];
  const pane = { id: 7, active: true, holdsFocus: () => true };
  const around = (tab: ReactNode) => <PaneContext.Provider value={pane}>{tab}</PaneContext.Provider>;
  const first = await mount([question(fields)], around);
  expect(screen.getByLabelText("열쇠")).toHaveAttribute("type", "password");
  type("누구", "나");
  type("열쇠", "s3cret-value");
  expect(everything()).not.toContain("s3cret-value");
  expect(JSON.stringify(useDrafts.getState())).not.toContain("s3cret-value");
  first.view.unmount();
  await mount([question(fields)], around);
  expect(screen.getByLabelText("누구")).toHaveValue("나");
  expect(screen.getByLabelText("열쇠")).toHaveValue("");
});

test("the_words_on_screen_go_into_the_draft", async () => {
  useDrafts.getState().set("c", "먼저 쓴 글");
  const color = field("q1", { label: "색", kind: "one", options: colors });
  const chat = await mount([asked(1, [field("q0", { label: "지난 질문" })]), asked(2, [color])]);
  // Only the last answer has a form.
  expect(screen.queryByLabelText("지난 질문")).not.toBeInTheDocument();
  expect(screen.getByRole("log").textContent).toContain("지난 질문");
  fireEvent.click(screen.getByRole("radio", { name: "빨강" }));
  await act(async () => fireEvent.click(send()));
  expect(useDrafts.getState().text.c).toBe("먼저 쓴 글\n\n색: 빨강");
  expect(chat.sent()).toHaveLength(0);
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" })).toHaveFocus();
});

test("a number field sends what is on screen", async () => {
  const chat = await mount([question([field("n", { kind: "number", label: "수" })])]);
  const input = screen.getByLabelText("수");
  // A number input turns "12e" into nothing and changes under the wheel.
  expect(input).toHaveAttribute("type", "text");
  expect(input).toHaveAttribute("inputmode", "decimal");
  type("수", "12e");
  await act(async () => fireEvent.click(send()));
  expect(chat.sent()[0]).toMatchObject({ params: { answer: { fields: [{ name: "n", values: ["12e"] }] } } });
});

test.each([false, true])("review: inherited names are ordinary question fields, refuse=%s", async (refuse) => {
  const chat = await mount([
    question(
      ["constructor", "__proto__"].map((name) =>
        field(name, { kind: "one", options: colors, other: true, preset: ["red"] }),
      ),
    ),
  ]);
  expect(screen.getAllByRole("radio", { name: "빨강", checked: true })).toHaveLength(2);
  fireEvent.click(screen.getAllByRole("radio", { name: "파랑" })[0]!);
  type("__proto__ 직접 입력", "green");
  const button = refuse ? screen.getByRole("button", { name: "거절" }) : send();
  await act(async () => fireEvent.click(button));
  const answer = refuse
    ? { type: "choice", choice: "refuse" }
    : {
        type: "fields",
        fields: [
          { name: "constructor", values: ["blue"] },
          { name: "__proto__", values: ["green"] },
        ],
      };
  expect(chat.sent()[0]).toMatchObject({ params: { answer } });
});
