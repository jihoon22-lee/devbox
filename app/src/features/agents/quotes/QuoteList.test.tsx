import { act, fireEvent, screen } from "@testing-library/react";
import { partsOf, useParts } from "../chat/parts/parts";
import { forgetWindow } from "../chat/submission";
import { answerMask, button, mount } from "../chat/test-composer";
import { useDrafts, useSending } from "../detail/drafts";
import { QUOTE_REFUSED } from "./addQuote";

beforeEach(() => {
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
const comment = () => screen.getByLabelText("이 부분에 대한 의견");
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
  fireEvent.click(button(/^빼기$/));
  expect(partsOf("c").quotes).toHaveLength(0);
});
