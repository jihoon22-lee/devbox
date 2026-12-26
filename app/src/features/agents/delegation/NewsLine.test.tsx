import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { watchInput } from "../../../workbench/input";
import * as tabs from "../../../workbench/open";
import { feedOf } from "../chat/feed";
import { partsOf, useParts } from "../chat/parts/parts";
import { row, turn } from "../chat/test-composer";
import { ToComposerContext } from "../chat/toComposer";
import { QUOTE_REFUSED } from "../quotes/addQuote";
import { sourceText } from "../quotes/quote";
import { StartWire } from "../start/start-wire";
import { chatTask, conversation } from "../test-fixtures";
import { NewsLine } from "./NewsLine";
import { child, group } from "./test-children";

const task = chatTask("p");
beforeEach(() => {
  localStorage.clear();
  useParts.setState({ parts: {} });
});
async function mount(count = 1, running = false, previous?: string, focus = vi.fn(), repeat = false) {
  const wire = new StartWire({});
  wire.answers["agents.child_result"] = ({ number }) => ({ result: { text: "원본" + number, shortenedFrom: null } });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text: String(text).replace("원본", "가림"), count: 1 } });
  wire.answers["agents.news_taken"] = () => ({ result: {} });
  const data = group(...[1, 2, 3].slice(0, count).map((n) => child("finished", n, { answer: "요약" })));
  data.news = data.children.map(({ number, task }) => ({
    number,
    id: number + 10,
    task: previous ?? task!,
    atMs: 1,
    what: "finished",
  }));
  if (repeat) {
    for (const child of data.children) {
      child.name = "검토";
      child.title = "같은 제목";
    }
    data.news.push({ ...data.news[1]!, id: 14 });
  }
  const feed = feedOf(wire.client, "p");
  const items = ["a", "b"].map((id) => row(id, { state: "queued", content: { type: "text", text: "예약" + id } }));
  feed.accept(
    conversation("p", { delegates: true, turn: running ? turn : null, queue: { direct: null, paused: null, items } }),
  );
  render(
    <RpcProvider client={wire.client}>
      <ToComposerContext.Provider value={focus}>
        <NewsLine task={task}>{data}</NewsLine>
      </ToComposerContext.Provider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return { wire, feed };
}
const add = () => fireEvent.click(screen.getByRole("button", { name: "검토 지시에 넣기" }));
test("colliding titles and successive outcomes identify the selected news", async () => {
  const { wire } = await mount(2, false, undefined, vi.fn(), true);
  expect(screen.getByText(/같은 제목 · 1번/)).toBeVisible();
  expect(screen.getByText(/같은 제목 · 2번.*소식 12/)).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: /같은 제목 · 2번.*소식 14.*지시에 넣기/ }));
  await waitFor(() => expect(wire.request("agents.news_taken").params).toEqual({ id: "p", news: [14] }));
  expect(wire.request("agents.child_result").params).toEqual({ id: "p", number: 2, news: 14 });
});
test("news_goes_into_the_draft_and_starts_nothing", async () => {
  const { wire, feed } = await mount(3);
  expect(screen.getAllByText(/가 끝났습니다\./)).toHaveLength(3);
  fireEvent.click(screen.getByRole("button", { name: "모두 지시에 넣기" }));
  await waitFor(() =>
    expect(wire.requests("agents.news_taken").map((m) => m.params)).toEqual([{ id: "p", news: [11, 12, 13] }]),
  );
  expect(wire.request("agents.child_result", 0).params).toEqual({ id: "p", number: 1, news: 11 });
  expect(partsOf("p").quotes.map((q) => q.text)).toEqual(["가림1", "가림2", "가림3"]);
  expect(sourceText(partsOf("p").quotes[0]!.source)).toBe("맡긴 작업 ‘검토’의 답");
  expect(feed.conversation()?.queue.items.map((q) => q.content)).toEqual([
    { type: "text", text: "예약a" },
    { type: "text", text: "예약b" },
  ]);
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(wire.requests("agents.queue")).toHaveLength(0);
});
test("two_windows_add_it_once", async () => {
  const a = await mount();
  const b = await mount();
  for (const button of screen.getAllByRole("button", { name: "검토 지시에 넣기" })) fireEvent.click(button);
  await waitFor(() => expect([a, b].map(({ wire }) => wire.requests("agents.news_taken").length)).toEqual([1, 1]));
  expect(partsOf("p").quotes).toHaveLength(1);
});
test("a_locked_store_keeps_the_news", async () => {
  const { wire } = await mount();
  wire.answers["secrets.mask"] = () => ({ error: { code: "secrets_locked" } });
  add();
  expect(await screen.findByText(QUOTE_REFUSED.locked)).toBeInTheDocument();
  expect(wire.requests("agents.news_taken")).toHaveLength(0);
  expect(partsOf("p").quotes).toHaveLength(0);
  expect(screen.getByText("‘검토’가 끝났습니다.")).toBeInTheDocument();
});
test("news_waits_while_the_parent_runs", async () => {
  await mount(1, true);
  expect(screen.queryByRole("button")).toBeNull();
});
test("closing takes just the news", async () => {
  const { wire } = await mount();
  fireEvent.click(screen.getByRole("button", { name: "검토 닫기" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: "검토 닫기" })).toBeNull());
  expect(wire.request("agents.news_taken").params).toEqual({ id: "p", news: [11] });
  expect(wire.requests("agents.child_result")).toHaveLength(0);
});

test("a batch only takes answers that reached the draft", async () => {
  const { wire } = await mount(3);
  wire.answers["agents.child_result"] = ({ number }) => ({
    result: { text: number === 2 ? null : "원본" + number, shortenedFrom: null },
  });
  fireEvent.click(screen.getByRole("button", { name: "모두 지시에 넣기" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("지시에 넣을 답이 없습니다.");
  expect(wire.request("agents.news_taken").params).toEqual({ id: "p", news: [11, 13] });
  expect(partsOf("p").quotes.map((q) => q.text)).toEqual(["가림1", "가림3"]);
  expect(screen.getByText(/‘시험’/)).toBeInTheDocument();
});

test("reviewed news follows the receipt across a continuation", async () => {
  const open = vi.spyOn(tabs, "openTarget");
  const { wire } = await mount(1, false, "old");
  wire.answers["agents.child_result"] = ({ news }) => ({
    result: { text: news === 11 ? "이전 답" : "새 답", shortenedFrom: null },
  });
  expect(screen.getByText(/‘검토’/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "검토 열기" }));
  expect(open.mock.calls[0]?.[0]).toEqual({ kind: "agent", id: "old" });
  add();
  await waitFor(() => expect(wire.requests("agents.news_taken")).toHaveLength(1));
  expect(partsOf("p").quotes[0]?.text).toBe("이전 답");
});
test("reviewed storage failure preserves the receipt, and another window can recover", async () => {
  const { wire } = await mount();
  const original = Storage.prototype.setItem;
  const fail = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === "devbox.agentParts") throw new Error("quota");
    original.call(this, key, value);
  });
  try {
    add();
    expect(await screen.findByRole("alert")).toHaveTextContent(/저장/);
    expect(wire.requests("agents.news_taken")).toHaveLength(0);
    expect(partsOf("p").quotes).toHaveLength(0);
  } finally {
    fail.mockRestore();
  }
  const saved = {
    id: "other",
    source: { kind: "child", number: 1, title: "검토" },
    text: "가림1",
    masked: 1,
    note: "내 글",
    atMs: 1,
  };
  localStorage.setItem("devbox.agentParts", JSON.stringify({ p: { images: [], pending: [], quotes: [saved] } }));
  add();
  await waitFor(() => expect(wire.requests("agents.news_taken")).toHaveLength(1));
  expect(partsOf("p").quotes).toEqual([saved]);
});
test("reviewed news preserves focus until a keyboard dismissal", async () => {
  const focus = vi.fn();
  const { wire } = await mount(1, false, undefined, focus);
  delete wire.answers["agents.news_taken"];
  const close = screen.getByRole("button", { name: "검토 닫기" });
  close.focus();
  expect(fireEvent.keyDown(close, { key: "Enter", repeat: true })).toBe(false);
  fireEvent.click(close);
  expect(close).toHaveFocus();
  expect(close).toHaveAttribute("aria-disabled", "true");
  await waitFor(() => expect(wire.requests("agents.news_taken")).toHaveLength(1));
  await act(async () => wire.reply("agents.news_taken", {}));
  expect(focus).toHaveBeenCalledOnce();
});

test("finishing a pending dismissal never moves an active composition", async () => {
  const focus = vi.fn();
  const { wire } = await mount(1, false, undefined, focus);
  delete wire.answers["agents.news_taken"];
  const close = screen.getByRole("button", { name: "검토 닫기" });
  close.focus();
  fireEvent.click(close);
  await waitFor(() => expect(wire.requests("agents.news_taken")).toHaveLength(1));
  const unwatch = watchInput(window);
  try {
    render(<textarea aria-label="입력" />);
    const input = screen.getByRole("textbox");
    input.focus();
    fireEvent.compositionStart(input, { data: "ㄱ" });
    await act(async () => wire.reply("agents.news_taken", {}));
    expect(input).toHaveFocus();
    expect(focus).not.toHaveBeenCalled();
    fireEvent.compositionEnd(input, { data: "가" });
  } finally {
    unwatch();
  }
});
