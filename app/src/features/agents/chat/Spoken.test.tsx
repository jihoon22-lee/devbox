import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Copy } from "./markdown/CodeBlock";
import { Spoken } from "./Spoken";
import { mountTab } from "./test-tab";
import { sizedList } from "./testing";

const writeText = vi.fn();
beforeEach(() => {
  writeText.mockReset().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a_copy_is_told_by_a_box_that_was_there_before", async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  localStorage.clear();
  await mountTab();
  const boxes = screen.getAllByRole("status");
  vi.useFakeTimers();
  const copy = screen.getByRole("button", { name: "복사" });
  const told = () => boxes.filter((box) => box.textContent).map((box) => [box.textContent, box.isConnected]);
  for (let time = 0; time < 2; time++) {
    await act(async () => fireEvent.click(copy));
    expect(told()).toEqual([["복사했습니다", true]]);
    // Empty again: the same words are read again only then.
    act(() => void vi.advanceTimersByTime(2000));
    expect(told()).toEqual([]);
  }
  expect(writeText).toHaveBeenLastCalledWith("처음");
});

test("a second copy right after the first is told again", async () => {
  render(
    <Spoken>
      <Copy text="x" />
    </Spoken>,
  );
  const copy = screen.getByRole("button", { name: "복사" });
  const box = screen.getByRole("status");
  // A screen reader reads what changes, so the box may not hold the very same words.
  let before = box.textContent;
  for (let time = 0; time < 3; time++) {
    await act(async () => fireEvent.click(copy));
    expect(box).toHaveTextContent(/^복사했습니다$/);
    expect(box.textContent).not.toBe(before);
    before = box.textContent;
  }
});

test("a copy that fails is told as well", async () => {
  writeText.mockRejectedValue(new Error("no"));
  render(
    <Spoken>
      <Copy text="x" />
    </Spoken>,
  );
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "복사" })));
  expect(screen.getByRole("status")).toHaveTextContent("복사하지 못했습니다");
});
