import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import type { ChatField, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import buttonStyles from "../../../ui/Button.module.css";
import { PaneContext } from "../../../workbench/pane";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { fakeLayout } from "./test-layout";
import { sizedList } from "./testing";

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
