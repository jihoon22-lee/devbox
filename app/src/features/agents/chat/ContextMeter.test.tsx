import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatConversation, ContextUse } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import type { AgentTask } from "../model";
import { chatTask, conversation } from "../test-fixtures";
import { ContextMeter } from "./ContextMeter";
import * as views from "./contextView";
import { feedOf } from "./feed";
import { fakeClock } from "./test-layout";
import { mountTab } from "./test-tab";
import { nextFrame, openRow, row, sizedList, timelinePage, wired } from "./testing";

vi.mock("./contextView", async (original) => {
  const actual = await original<typeof views>();
  return { ...actual, tokensText: vi.fn(actual.tokensText) };
});

let later: ReturnType<typeof fakeClock>["later"];
beforeEach(() => {
  ({ later } = fakeClock());
});
afterEach(cleanup);

const features = { steer: false, compact: true, slashText: false, work: false, images: false };
const turn = { id: "t", by: "user" as const, startedMs: 1 };
const use = (used: number | null, size: number | null): ContextUse => ({ used, size });

async function mount(state: Partial<ChatConversation> = {}, task: AgentTask = chatTask("m")) {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, task.id);
  const become = (next: Partial<ChatConversation>) => act(() => feed.accept(conversation(task.id, next)));
  become(state);
  const view = render(
    <RpcProvider client={wire.client}>
      <ContextMeter feed={feed} task={task} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return { wire, feed, task, view, become };
}
const press = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));
const confirm = () =>
  act(async () =>
    fireEvent.click(
      within(screen.getByRole("dialog", { name: "문맥을 압축할까요?" })).getByRole("button", { name: "문맥 압축" }),
    ),
  );
const bar = () => screen.getByRole("meter", { name: "문맥" });

test("with a limit the context is told with a bar", async () => {
  await mount({ context: use(120_000, 258_000) });
  expect(bar()).toHaveTextContent("문맥 12만 / 25.8만");
  expect(bar()).toHaveAttribute("title", "문맥 258,000 토큰 가운데 120,000");
  expect(bar()).toHaveAttribute("aria-valuetext", "문맥 258,000 토큰 가운데 120,000");
  expect(bar()).toHaveAttribute("aria-valuenow", "120000");
  expect(bar()).toHaveAttribute("aria-valuemax", "258000");
});

test("without a limit there is a number and no bar", async () => {
  const chat = await mount({ context: use(120_000, null) });
  expect(chat.view.container).toHaveTextContent(/^문맥 12만$/);
  expect(screen.queryByRole("meter")).toBeNull();
  // Nought is what the tool told.
  chat.become({ head: 2, context: use(0, null) });
  expect(chat.view.container).toHaveTextContent(/^문맥 0$/);
});

test.each([null, use(null, null), use(null, 258_000)])("what was not told is not a number: %j", async (context) => {
  const chat = await mount({ context });
  expect(chat.view.container).toHaveTextContent(/^문맥: 다음 답변 뒤 표시$/);
  expect(screen.queryByRole("meter")).toBeNull();
});

test("the bar stops at its end, the words do not", async () => {
  await mount({ context: use(300_000, 258_000) });
  expect(bar()).toHaveTextContent("문맥 30만 / 25.8만");
  expect(bar()).toHaveAttribute("aria-valuenow", "258000");
  expect(bar().querySelector<HTMLElement>("[data-fill]")!.style.width).toBe("100%");
});

test("the_accumulated_tokens_are_not_the_context", async () => {
  const chat = await mount({
    context: null,
    tokens: { input: 900_000, output: 0, cacheRead: 0, cacheWrite: 0 },
  });
  expect(chat.view.container).toHaveTextContent(/^문맥: 다음 답변 뒤 표시$/);
});

test.each<[string, Partial<ChatConversation>, AgentTask?]>([
  ["a closed task", {}, chatTask("m", "closed")],
  ["a tool that cannot be told", { process: "unknown" }],
])("%s has no context", async (_, state, task) => {
  const chat = await mount({ features, context: use(1, 2), ...state }, task);
  expect(chat.view.container).toBeEmptyDOMElement();
});

test("a tool that cannot compact has no button", async () => {
  await mount({ context: use(1_000, null) });
  expect(screen.queryByRole("button")).toBeNull();
});

test("the_reason_is_told_when_it_cannot", async () => {
  const chat = await mount({ features, turn });
  expect(screen.queryByRole("button", { name: "문맥 압축" })).toBeNull();
  await press("문맥: 다음 답변 뒤 표시");
  const button = screen.getByRole("button", { name: "문맥 압축" });
  expect(button).toHaveAttribute("aria-disabled", "true");
  await press("문맥 압축");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("status")).toHaveTextContent("답변이 끝난 뒤에 쓸 수 있습니다.");
  expect(chat.wire.requests("agents.compact")).toHaveLength(0);
  // Not said once it no longer holds.
  chat.become({ head: 2, features });
  expect(screen.getByRole("status")).toBeEmptyDOMElement();
  expect(button).not.toHaveAttribute("aria-disabled");
});

test("one confirmed press asks once, with the generation that was drawn", async () => {
  const chat = await mount({ features, generation: 3 });
  await press("문맥 압축");
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "도구가 지금까지의 내용을 요약으로 바꿉니다. 자세한 내용은 도구가 잊을 수 있습니다. Devbox의 대화 기록은 그대로 남습니다.",
  );
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  await press("취소");
  expect(chat.wire.requests("agents.compact")).toHaveLength(0);
  await press("문맥 압축");
  chat.become({ head: 2, features, generation: 4 });
  await later();
  await confirm();
  expect(screen.queryByRole("dialog")).toBeNull();
  await waitFor(() => expect(chat.wire.requests("agents.compact")).toHaveLength(1));
  expect(chat.wire.request("agents.compact", -1).params).toEqual({ id: "m", generation: 3 });
  const waiting = screen.getByRole("button", { name: "문맥 압축하는 중…" });
  expect(waiting).toHaveAttribute("aria-disabled", "true");
  await act(async () => fireEvent.click(waiting));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("the button is held until the state is read", async () => {
  const chat = await mount({ features });
  act(() => void chat.feed.retain());
  const { asked, stated, reply, state } = wired(chat.wire);
  await asked(1);
  await reply(timelinePage([], 1));
  await state(chat.feed.conversation());
  await press("문맥 압축");
  await later();
  await confirm();
  await waitFor(() => expect(chat.wire.requests("agents.compact")).toHaveLength(1));
  await act(async () => chat.wire.reply("agents.compact", {}));
  await stated(2);
  // Answered, and it is not yet told that the tool compacts.
  const held = screen.getByRole("button", { name: "문맥 압축하는 중…" });
  expect(held).toHaveAttribute("aria-disabled", "true");
  await state(conversation("m", { head: 2, features, compacting: 1 }));
  await screen.findByRole("button", { name: "문맥: 다음 답변 뒤 표시" });
  await press("문맥: 다음 답변 뒤 표시");
  expect(await screen.findByRole("button", { name: "문맥 압축" })).toHaveAttribute("aria-disabled", "true");
});

test("a refusal with no turn goes away once the button is free again", async () => {
  const chat = await mount({ features });
  await press("문맥 압축");
  await later();
  await confirm();
  await waitFor(() => expect(chat.wire.requests("agents.compact")).toHaveLength(1));
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.compact", -1).id,
      error: { code: "agents.compact_unavailable", detail: {} },
    }),
  );
  chat.become({ head: 2, features, requests: [1] });
  expect(screen.getByRole("status")).toHaveTextContent("지금은 문맥을 압축할 수 없습니다");
  chat.become({ head: 3, features });
  expect(screen.getByRole("status")).toBeEmptyDOMElement();
});

test("a held Enter does not press [문맥 압축] again", async () => {
  await mount({ features });
  const button = screen.getByRole("button", { name: "문맥 압축" });
  // The dialog gives the focus back here while the key that answered it may still be down.
  expect(fireEvent.keyDown(button, { key: "Enter", repeat: true })).toBe(false);
  expect(fireEvent.keyDown(button, { key: "Enter" })).toBe(true);
  // A held Tab goes on to the next one.
  expect(fireEvent.keyDown(button, { key: "Tab", repeat: true })).toBe(true);
});

test("a_turn_that_starts_while_asking", async () => {
  const chat = await mount({ features });
  await press("문맥 압축");
  chat.become({ head: 2, features, turn });
  await later();
  await confirm();
  await waitFor(() => expect(chat.wire.requests("agents.compact")).toHaveLength(1));
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.compact", -1).id,
      error: { code: "agents.compact_unavailable", detail: {} },
    }),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("status")).toHaveTextContent(
    "지금은 문맥을 압축할 수 없습니다 답변과 요청이 끝난 뒤 다시 시도하세요.",
  );
  expect(chat.wire.requests("agents.compact")).toHaveLength(1);
  // It was about that turn.
  chat.become({ head: 3, features });
  expect(screen.getByRole("status")).toBeEmptyDOMElement();
});

test("compaction_is_done_only_when_the_tool_says_so", async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  const chat = await mountTab({ features });
  const rows = () => screen.getByRole("log").querySelectorAll("[data-row]").length;
  const before = rows();
  await press("문맥 압축");
  await later();
  await confirm();
  await waitFor(() => expect(chat.requests("agents.compact")).toHaveLength(1));
  await act(async () => chat.reply("agents.compact", {}));
  expect(screen.queryByText("문맥을 압축했습니다")).toBeNull();
  expect(rows()).toBe(before);

  const feed = feedOf(chat.client, "c");
  const { notice, reads, reply } = wired(chat);
  const count = reads().length;
  await act(async () => notice(2, [], 0, "c"));
  await waitFor(() => expect(reads().length).toBeGreaterThan(count));
  await reply(timelinePage([row(2, { kind: "compaction", status: "done" })], 2));
  await nextFrame();
  expect(feed.row(2)?.body.kind).toBe("compaction");
  expect(screen.getByText("문맥을 압축했습니다")).toBeInTheDocument();
  expect(screen.getByText("처음")).toBeInTheDocument();
  expect(rows()).toBe(before + 1);
});

test("text that arrives, and another part of the conversation, draw the meter again not once", async () => {
  const chat = await mount({ context: use(1_000, 2_000) });
  act(() => void chat.feed.retain());
  const { asked, reply, notice, state } = wired(chat.wire);
  await asked(1);
  await reply(timelinePage([openRow(1, "", 0)], 1));
  await state(chat.feed.conversation());
  const drawn = vi.mocked(views.tokensText);
  drawn.mockClear();
  // The clock stands still, and pieces wait for a while after a key.
  await later(10_000);
  for (let part = 1; part <= 5; part++) {
    await act(async () => notice(1, [{ position: 1, part, text: "글" }], 0, chat.task.id));
    await nextFrame();
  }
  chat.become({ head: 9, context: use(1_000, 2_000), sending: null, chosen: { model: "m" } });
  expect(chat.feed.conversation()?.chosen).toEqual({ model: "m" });
  expect(drawn).not.toHaveBeenCalled();
});

test("a full seat during compaction never repeats the request", async () => {
  const { wire } = await mount({ features });
  await press("문맥 압축");
  await later();
  await confirm();
  await waitFor(() => expect(wire.requests("agents.compact")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.compact").id,
      error: { code: "agents.seats_full", detail: { limit: 1, running: [{ id: "t1", title: "검토", closed: false }] } },
    }),
  );
  expect(await screen.findByRole("dialog")).toHaveTextContent("지금 실행 중: 검토");
  await press("취소");
  expect(wire.requests("agents.compact")).toHaveLength(1);
});
