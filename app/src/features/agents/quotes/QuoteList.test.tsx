import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { PartsRow } from "../chat/parts/PartsRow";
import { partsOf, useParts } from "../chat/parts/parts";
import { forgetWindow } from "../chat/submission";
import { answerMask, button, mount } from "../chat/test-composer";
import { ToComposerContext } from "../chat/toComposer";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask } from "../test-fixtures";
import { QUOTE_REFUSED } from "./addQuote";

beforeEach(() => {
  if (useParts.getState().conflicts.c) useParts.getState().resolve("c", false);
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {} });
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [{ id: "q", source: { kind: "terminal", title: "shell" }, text: "본문", masked: 0, atMs: 1, note: "" }],
  }));
});
test("Claude gets a visible warning for a copied file word in a collapsed quote", async () => {
  useParts.getState().change("c", (now) => ({ ...now, quotes: [{ ...now.quotes[0]!, text: "첫 줄\n@private" }] }));
  await mount({ state: { tool: "claude" } });
  expect(screen.getByText(/Claude Code가 이 파일/)).toHaveTextContent("@private");
});

test("identifies each comment and removal by ordinal and source", async () => {
  useParts.getState().change("c", (now) => ({ ...now, quotes: [...now.quotes, { ...now.quotes[0]!, id: "q2" }] }));
  await mount();
  for (const at of [1, 2]) {
    expect(screen.getByLabelText(new RegExp("의견.*" + at + ".*shell"))).toBeVisible();
    expect(button(new RegExp("빼기.*" + at + ".*shell"))).toBeVisible();
  }
});

const comment = () => screen.getByLabelText(/^이 부분에 대한 의견/);
test("a late acceptance keeps a comment edited meanwhile in another window", async () => {
  const chat = await mount();
  fireEvent.change(comment(), { target: { value: "보낼 의견" } });
  chat.press();
  await answerMask(chat.wire);
  await chat.sent(1);
  const all = JSON.parse(localStorage.getItem("devbox.agentParts")!);
  const quote = all.c.quotes[0];
  quote.note = "다른 의견";
  quote.edit = "another";
  localStorage.setItem("devbox.agentParts", JSON.stringify(all));
  await chat.answer();
  expect(partsOf("c").quotes[0]?.note).toBe("다른 의견");
});
test("the quote budget includes comments and a composing syllable cannot submit", async () => {
  const chat = await mount();
  expect(screen.queryByText(/남은 양/)).toBeNull();
  const box = comment();
  fireEvent.compositionStart(box);
  fireEvent.change(box, { target: { value: "한ㄱ" } });
  fireEvent.keyDown(box, { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.click(button(/^보내기/));
  await act(async () => {});
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  fireEvent.compositionEnd(box);
  fireEvent.change(box, { target: { value: "가".repeat(20000) } });
  expect(screen.getByText(/남은 양/)).toBeVisible();
  fireEvent.change(box, { target: { value: "가".repeat(22000) } });
  expect(screen.getByText(QUOTE_REFUSED.tooLong)).toBeVisible();
  chat.press();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  fireEvent.click(button(/^빼기/));
  expect(partsOf("c").quotes).toHaveLength(0);
});

const key = "devbox.agentParts";
const savedQuotes = () => JSON.parse(localStorage.getItem(key)!).c?.quotes ?? [];

test.each([
  { peer: "저장한 의견", mine: "쓰던 의견" },
  { peer: "저장한 의견", mine: "" },
  { peer: "저장한 의견", mine: undefined },
  { peer: undefined, mine: "쓰던 의견" },
])("before the storage event, a quote change keeps both versions ($peer, $mine)", async ({ peer, mine }) => {
  const chat = await mount();
  chat.type("지시");
  fireEvent.change(comment(), { target: { value: "함께 본 의견" } });
  const oldValue = localStorage.getItem(key);
  const [seen] = savedQuotes();
  const quotes = peer ? [{ ...seen, note: peer, edit: "other" }] : [];
  const newValue = JSON.stringify({ c: { ...partsOf("c"), quotes } });
  localStorage.setItem(key, newValue);

  if (mine !== undefined) fireEvent.change(comment(), { target: { value: mine } });
  else fireEvent.click(button(/^빼기/));
  await act(async () => {
    await navigator.locks.request("devbox.agentDrafts", () => {});
    window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue }));
  });
  expect(savedQuotes()).toEqual(quotes);
  expect(partsOf("c").quotes.map((q) => q.note)).toEqual(mine === undefined ? [] : [mine]);
  if (peer) expect(screen.getByLabelText(/^저장한 의견.*shell/)).toHaveValue(peer);
  else expect(screen.getByText(/다른 창에서 이 인용을 뺐습니다/)).toBeVisible();
  if (mine === undefined) expect(screen.getByText(/이 창에서 이 인용을 뺐습니다/)).toBeVisible();
  expect(button(/^이 창의 변경 유지/)).toBeVisible();
  expect(button(/^보내기/)).toHaveAttribute("aria-disabled", "true");
  chat.press();
  expect(chat.wire.requests("secrets.mask")).toHaveLength(0);
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);

  fireEvent.click(button(/^이 창의 변경 유지/));
  expect(button(/^보내기/)).not.toHaveAttribute("aria-disabled", "true");
  expect(savedQuotes()).toEqual(partsOf("c").quotes);
  expect(partsOf("c").quotes.map((q) => q.note)).toEqual(mine === undefined ? [] : [mine]);
});

test("reviewing the latest comment keeps keyboard focus until the choice is accepted", async () => {
  const wire = new ProjectWire();
  const focus = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <ToComposerContext value={focus}>
        <PartsRow task={chatTask("c")} disabled={false} />
      </ToComposerContext>
    </RpcProvider>,
  );
  await act(async () => {});
  const [seen] = savedQuotes();
  const save = (note: string) => {
    const quotes = [{ ...seen, note, edit: note }];
    localStorage.setItem(key, JSON.stringify({ c: { ...partsOf("c"), quotes } }));
  };
  save("다른 창");
  const field = comment();
  field.focus();
  fireEvent.change(field, { target: { value: "이 창" } });
  fireEvent.change(field, { target: { value: "이 창에서 계속 씀" } });
  expect(field).toHaveFocus();
  const preview = () => screen.getByLabelText(/^저장한 의견.*shell/);
  expect(preview()).toHaveAttribute("readonly");
  expect(preview()).toHaveValue("다른 창");
  const user = userEvent.setup();
  const choose = button(/^저장한 내용 사용/);
  preview().focus();
  await user.tab();
  expect(button(/^이 창의 변경 유지/)).toHaveFocus();
  await user.tab();
  expect(choose).toHaveFocus();
  for (const note of ["다른 창에서 고침", "다른 창에서 또 고침"]) {
    save(note);
    await user.keyboard("{Enter}");
    expect(choose).toHaveFocus();
    expect(fireEvent.keyDown(choose, { key: "Enter", repeat: true })).toBe(false);
    expect(fireEvent.keyDown(choose, { key: " ", repeat: true })).toBe(false);
    expect(fireEvent.keyDown(choose, { key: "Tab", repeat: true })).toBe(true);
    expect(preview()).toHaveValue(note);
    expect(field).toHaveValue("이 창에서 계속 씀");
  }
  await user.keyboard("{Enter}");
  expect(field).toHaveValue("다른 창에서 또 고침");
  expect(focus).toHaveBeenCalledTimes(1);
  expect(choose).not.toBeInTheDocument();
});
