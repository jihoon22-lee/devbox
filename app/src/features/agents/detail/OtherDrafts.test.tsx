import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { dismissCopy, useDraftCopies } from "./draftCopies";
import { activeEditors } from "./draftInput";
import { DRAFT_KEY, stored } from "./draftStorage";
import { composingDrafts, finishEditorInput, stampOf, useDrafts } from "./drafts";
import { OtherDrafts } from "./OtherDrafts";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test("reviewing a displaced draft never sends or merges it and dismisses only the exact copy", async () => {
  const task = "one";
  const item = { text: "다른 창에서 회수\u200B", owner: "original" };
  const stale = { ...item, owner: "old" };
  const state = { text: { one: "현재 글" }, marks: {}, copies: { one: [item], two: [stale] } };
  localStorage.setItem(DRAFT_KEY, JSON.stringify({ state, version: 0 }));
  useDraftCopies.setState({ copies: state.copies, failed: {} });
  render(<OtherDrafts id={task} />);
  const notice = screen.getByText("초안을 따로 보관했습니다");
  expect(notice).toBeVisible();
  expect(await dismissCopy(task, stale)).toBe(false);
  fireEvent.click(notice);
  expect(screen.getByRole("button", { name: "보관한 글 복사" })).toBeVisible();
  expect(screen.getByText(/다른 창에서 회수/)).not.toHaveTextContent(item.text);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "이 보관본만 지우기" }));
    await navigator.locks.request(DRAFT_KEY, () => {});
  });
  expect(notice).not.toBeInTheDocument();
  expect(stored()).toMatchObject({ copies: { two: [stale] }, text: state.text });
  expect(stored()?.copies?.one).toBeUndefined();
});

test("storage failure warns before closing a window and the next saved change clears it", async () => {
  const task = "two";
  localStorage.clear();
  await useDrafts.persist.rehydrate();
  useDraftCopies.setState({ copies: {}, failed: {} });
  render(<OtherDrafts id={task} />);
  const fail = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  const change = (text: string) =>
    act(async () => {
      useDrafts.getState().set(task, text);
      await navigator.locks.request(DRAFT_KEY, () => {});
    });
  await change("이 창에만");
  expect(screen.getByRole("alert")).toHaveTextContent("창을 닫기 전에");
  expect(useDrafts.getState().text[task]).toBe("이 창에만");
  fail.mockRestore();
  await change("다시 저장");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(stored()?.text[task]).toBe("다시 저장");
});

test.each(["confirmed", "closed", "retried"])(
  "a local replacement offers its original only after interruption (%s)",
  async (kind) => {
    const interrupted = kind !== "confirmed";
    const task = "replace";
    localStorage.clear();
    await useDrafts.persist.rehydrate();
    useDraftCopies.setState({ copies: {}, failed: {} });
    const text = "삭제할 원문".repeat(30);
    const drafts = useDrafts.getState();
    drafts.set(task, text);
    const input = { text, stamp: stampOf(task), saved: true, editor: true, interrupted: false };
    activeEditors.set(task, input);
    composingDrafts.add(task);
    render(<OtherDrafts id={task} />);
    for (const letter of ["ㅎ", "하", "한"]) {
      if (kind === "retried" && letter === "한")
        vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
          throw new DOMException("quota", "QuotaExceededError");
        });
      act(() => drafts.write(task, letter, { origin: "typed" }, input));
      expect(screen.queryByText(/초안을 따로 보관했습니다/)).toBeNull();
      expect(screen.queryByRole("alert")).toBeNull();
    }
    await act(async () => {
      input.interrupted = interrupted;
      finishEditorInput(task, input);
      await navigator.locks.request(DRAFT_KEY, () => {});
    });
    if (interrupted) {
      const writeText = vi.fn().mockResolvedValue(undefined);
      vi.stubGlobal("navigator", Object.assign(Object.create(navigator), { clipboard: { writeText } }));
      fireEvent.click(screen.getByText("초안을 따로 보관했습니다"));
      await act(async () => {
        fireEvent.click(screen.getByRole("button", { name: "보관한 글 복사" }));
      });
      expect(writeText).toHaveBeenCalledWith(text);
      fireEvent.click(screen.getByRole("button", { name: "이 보관본만 지우기" }));
      await act(async () => navigator.locks.request(DRAFT_KEY, () => {}));
    }
    expect(screen.queryByText(/초안을 따로 보관했습니다/)).toBeNull();
    expect(stored()?.text[task]).toBe("한");
    expect(stored()?.copies?.[task]).toBeUndefined();
  },
);
