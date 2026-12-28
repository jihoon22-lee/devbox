import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { Markdown } from "./Markdown";

const head = "원문 <button>가짜</button>\r\n";
const text = head + "가".repeat(16383 - head.length) + "🚀" + "a".repeat(290_000) + "\n\n마지막";

afterEach(() => {
  getSelection()?.removeAllRanges();
  cleanup();
});

it("makes a first long answer available while parsing and keeps its new letters in order", () => {
  const view = render(<Markdown text={text} open keep="4:answer" />);
  const raw = () => view.container.querySelector("[data-reading]")!;
  expect(raw().textContent === text).toBe(true);
  expect(raw().querySelector("button")).toBeNull();
  expect(raw().querySelectorAll("*").length).toBeLessThan(100);
  for (const part of raw().children) {
    expect(part.textContent).not.toMatch(/[\ud800-\udfff]/u);
  }
  view.rerender(<Markdown text={text + " 이어 쓰는 중"} open keep="4:answer" />);
  expect(raw().textContent === text + " 이어 쓰는 중").toBe(true);
  view.rerender(<Markdown text={"다른 답변"} open keep="4:answer" />);
  expect(view.container.textContent).toBe("다른 답변");
});

it("shows a dense list even before its first parse below 64 KiB", () => {
  const list = "- x\n".repeat(12000);
  const view = render(<Markdown text={list} open keep="4:answer" height={90} />);
  expect(view.container.querySelector("[data-reading]")?.textContent === list).toBe(true);
});

it("lays out the source across slices only for a browser find", () => {
  const view = render(
    <>
      <input aria-label="옆 편집기" onKeyDown={(event) => event.preventDefault()} />
      <Markdown text={text} open keep="4:answer" height={90} />
    </>,
  );
  const raw = view.container.querySelector("[data-source]")!;
  fireEvent.keyDown(view.getByRole("textbox"), { key: "f", ctrlKey: true });
  expect(raw).not.toHaveAttribute("data-finding");
  fireEvent.keyDown(document, { key: "f", ctrlKey: true, shiftKey: true });
  fireEvent.keyDown(document, { key: "f", ctrlKey: true, altKey: true });
  expect(raw).not.toHaveAttribute("data-finding");
  fireEvent.keyDown(document, { key: "F3" });
  expect(raw).toHaveAttribute("data-finding");
});

it("keeps the source visible through the closing event and a pending drag", async () => {
  const view = render(<Markdown text={text} open keep="4:answer" height={90} />);
  const raw = view.container.querySelector("[data-reading]")!;
  fireEvent.pointerDown(raw.firstChild!);
  view.rerender(<Markdown text={text + " 글"} open={false} keep="4:answer" height={90} />);
  expect(raw.textContent === text + " 글").toBe(true);
  expect(raw.getAttribute("aria-busy")).toBe("true");
  await waitFor(() => expect(raw.getAttribute("aria-busy")).not.toBe("true"), { timeout: 10_000 });
  expect(raw.isConnected).toBe(true);
  fireEvent.pointerUp(document);
  expect(raw.isConnected).toBe(false);
  expect(view.container.textContent).toContain("마지막 글");
});

it("keeps both endpoints when the user extends a selection into new text", () => {
  const view = render(<Markdown text={text} open keep="4:answer" height={90} />);
  const raw = view.container.querySelector("[data-reading]")!;
  const words = raw.lastChild!.firstChild!;
  const columns = raw.childElementCount;
  const selection = getSelection()!;
  const from = words.textContent!.length - 3;
  selection.setBaseAndExtent(words, from, words, from + 3);
  fireEvent(document, new Event("selectionchange"));
  view.rerender(<Markdown text={text + " 추가"} open keep="4:answer" height={90} />);
  selection.setBaseAndExtent(words, from, raw.lastChild!.lastChild!, 3);
  fireEvent(document, new Event("selectionchange"));
  view.rerender(<Markdown text={text + " 추가 문장"} open keep="4:answer" height={90} />);
  expect(selection.toString()).toBe("마지막 추가");
  expect(raw.childElementCount).toBe(columns);
});

it("protects words selected in an unfinished answer until the range leaves", async () => {
  const view = render(<Markdown text={text} open keep="4:answer" />);
  const raw = view.container.querySelector("[data-reading]")!;
  const words = raw.firstChild!.firstChild!;
  const selection = getSelection()!;
  selection.setBaseAndExtent(words, 0, words, 2);
  fireEvent(document, new Event("selectionchange"));
  view.rerender(<Markdown text={text + " 글"} open={false} keep="4:answer" />);
  await waitFor(() => expect(raw.getAttribute("aria-busy")).not.toBe("true"), { timeout: 10_000 });
  expect(selection.toString()).toBe("원문");
  expect(selection.anchorNode).toBe(words);
  expect(raw.textContent === text + " 글").toBe(true);
  act(() => {
    selection.removeAllRanges();
    fireEvent(document, new Event("selectionchange"));
  });
  await waitFor(() => expect(view.container.querySelector("[data-reading]")).toBeNull());
  expect(view.container.textContent).toContain("마지막 글");
});
