import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { dismissCopy, useDraftCopies } from "./draftCopies";
import { DRAFT_KEY, stored } from "./draftStorage";
import { useDrafts } from "./drafts";
import { OtherDrafts } from "./OtherDrafts";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("reviewing a displaced draft never sends or merges it and dismisses only the exact copy", async () => {
  const task = "one";
  const item = { text: "다른 창에서 회수\u200B", owner: "original" };
  const stale = { ...item, owner: "old" };
  const state = { text: { one: "현재 글" }, marks: {}, copies: { one: [item], two: [stale] } };
  localStorage.setItem(DRAFT_KEY, JSON.stringify({ state, version: 0 }));
  useDraftCopies.setState({ copies: state.copies, failed: {} });
  render(<OtherDrafts id={task} />);
  expect(screen.getByText(/다른 창에서 수정한 초안/)).toBeVisible();
  expect(await dismissCopy(task, stale)).toBe(false);
  fireEvent.click(screen.getByText(/다른 창에서 수정한 초안/));
  expect(screen.getByText(/다른 창에서 회수/)).not.toHaveTextContent(item.text);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "이 보관본만 지우기" }));
    await navigator.locks.request(DRAFT_KEY, () => {});
  });
  expect(screen.queryByText(/다른 창에서 수정한 초안/)).toBeNull();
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
