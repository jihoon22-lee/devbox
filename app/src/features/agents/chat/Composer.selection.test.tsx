import { act, cleanup, fireEvent } from "@testing-library/react";
import { useDraftCopies } from "../detail/draftCopies";
import { DRAFT_KEY, stored } from "../detail/draftStorage";
import { composingDrafts, useDrafts, useSending } from "../detail/drafts";
import { chatTask } from "../test-fixtures";
import { forgetWindow } from "./submission";
import { mount } from "./test-composer";
import { boxText, chatEditor, composeText } from "./testing";

const original = "선택한 긴 원문".repeat(40);

beforeEach(async () => {
  localStorage.clear();
  await useDrafts.persist.rehydrate();
  useDrafts.setState({ text: {}, marks: {}, stamps: {}, revisions: {} });
  useDraftCopies.setState({ copies: {}, failed: {} });
  useSending.setState({ keys: {} });
  forgetWindow();
});
afterEach(cleanup);

test.each(["interrupted", "confirmed", "cancelled", "accepted", "late"])(
  "switching tasks while replacing a selection retains only an unfinished, unsent original (%s)",
  async (kind) => {
    const chat = await mount();
    useDrafts.getState().set("d", "다른 작업의 글");
    chat.type(original);
    const sending = kind === "accepted" || kind === "late";
    if (sending) {
      chat.press();
      await chat.sent(1);
    }
    const left = chat.box();
    act(() => chatEditor().dispatch({ selection: { anchor: 0, head: original.length } }));
    fireEvent.compositionStart(left);
    composeText("ㅎ", original.length);
    expect(stored()?.copies?.c?.map((copy) => copy.text)).toEqual([original]);
    if (kind === "accepted") await chat.answer();
    if (kind === "cancelled") composeText(original, 1);
    fireEvent.keyDown(left, { key: "Enter", ctrlKey: true, isComposing: true });
    if (kind === "confirmed") fireEvent.compositionEnd(left);
    chat.show({ task: chatTask("d") });
    if (kind !== "confirmed") fireEvent.compositionEnd(left);
    fireEvent.keyUp(left, { key: "Enter", ctrlKey: true });
    await act(async () => {
      await navigator.locks.request(DRAFT_KEY, () => {});
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(boxText()).toBe("다른 작업의 글");
    expect(composingDrafts.has("c")).toBe(false);
    expect(stored()?.inputs?.c).toBeUndefined();
    expect(stored()?.inputOwners?.c).toBeUndefined();
    if (kind === "late") {
      expect(stored()?.copies?.c?.map((copy) => copy.text)).toEqual([original]);
      await chat.answer();
    }
    chat.show({});
    const expected = kind === "cancelled" ? original : "ㅎ";
    expect(boxText()).toBe(expected);
    expect(stored()?.text.c).toBe(expected);
    const copies = kind === "interrupted" ? [original] : [];
    expect(stored()?.copies?.c?.map((copy) => copy.text) ?? []).toEqual(copies);
    expect(useDraftCopies.getState().copies.c?.map((copy) => copy.text) ?? []).toEqual(copies);
    expect(chat.wire.requests("agents.submit")).toHaveLength(sending ? 1 : 0);
  },
);

test.each([false, true])("a second composition respects whether the first one ended (%s)", async (ended) => {
  const chat = await mount();
  chat.type(original);
  act(() => chatEditor().dispatch({ selection: { anchor: 0, head: original.length } }));
  fireEvent.compositionStart(chat.box());
  composeText("ㅎ", original.length);
  fireEvent.keyDown(chat.box(), { key: "Enter", ctrlKey: true, isComposing: true });
  if (ended) fireEvent.compositionEnd(chat.box());
  fireEvent.compositionStart(chat.box());
  composeText("ㄴ");
  fireEvent.compositionEnd(chat.box());
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await navigator.locks.request(DRAFT_KEY, () => {});
  });
  expect(boxText()).toBe("ㅎㄴ");
  expect(stored()?.text.c).toBe("ㅎㄴ");
  expect(stored()?.inputs?.c).toBeUndefined();
  expect(stored()?.copies?.c?.map((copy) => copy.text) ?? []).toEqual(ended ? [] : [original]);
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});
