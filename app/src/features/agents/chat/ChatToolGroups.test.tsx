import { act, cleanup, createEvent, fireEvent, screen, waitFor } from "@testing-library/react";
import { openedOf } from "./opened";
import { savePlace } from "./places";
import { answerRow, answerRows, frames, mountList, requestRow, row, sizedList, timelinePage } from "./testing";

const command = (position: number, failed = false) =>
  row(
    position,
    {
      kind: "command",
      command: `echo item-${position}`,
      status: failed ? "failed" : "done",
      output: { text: `output-${position}`, leftOut: 0 },
      exitCode: failed ? 1 : 0,
    },
    { turn: "one" },
  );
const group = () => screen.getByRole("button", { name: /명령 \d+회/ });

beforeEach(() => {
  sizedList({ width: 800, height: 650, row: 100 });
  localStorage.clear();
  openedOf("a").clear();
});
afterEach(() => {
  getSelection()?.removeAllRanges();
  cleanup();
});

test("a collapsed tool sequence preserves the request and a jump restores the exact underlying row", async () => {
  const chat = await mountList(
    timelinePage([command(1), command(2), command(3, true), command(4), requestRow(5), answerRow(6)], 1),
  );
  expect(group()).toHaveAttribute("aria-expanded", "false");
  expect(chat.drawn()).toEqual([1, 3, 5, 6]);
  expect(screen.getByText(/echo item-3/)).toBeVisible();
  let jumped: Promise<boolean> | undefined;
  await act(async () => {
    jumped = chat.list().jump(2, "box");
  });
  await frames(4);
  expect(await jumped).toBe(true);
  expect(chat.log().querySelector('[data-row="2"]')).toHaveFocus();
  expect(group()).toHaveAttribute("aria-expanded", "true");
  expect(chat.drawn()).toEqual([1, 2, 3, 4, 5, 6]);
});

test("expansion retains individual long outputs through append and remount", async () => {
  const first = timelinePage([command(1), command(2)], 1);
  const chat = await mountList(first);
  expect(group()).toHaveAttribute("data-selectable");
  fireEvent.click(group());
  expect(group()).not.toHaveAttribute("data-selectable");
  expect(group()).toHaveStyle({ userSelect: "none" });
  fireEvent.click(screen.getByRole("button", { name: /echo item-2/ }));
  expect(screen.getByText("output-2")).toBeVisible();
  await chat.push(command(3));
  expect(group()).toHaveAttribute("aria-expanded", "true");
  expect(screen.getByText("output-2")).toBeVisible();
  chat.view.unmount();
  await mountList(first);
  await waitFor(() => expect(screen.getByText("output-2")).toBeVisible());
  fireEvent.click(group());
  expect(screen.queryByText("output-2")).toBeNull();
});

test("a selected tool row stays selectable when the next completed call arrives", async () => {
  const chat = await mountList(timelinePage([command(1)], 1));
  const text = screen.getByText(/echo item-1/);
  const selection = window.getSelection()!;
  const range = document.createRange();
  range.selectNodeContents(text);
  selection.removeAllRanges();
  selection.addRange(range);
  document.dispatchEvent(new Event("selectionchange"));
  await chat.push(command(2));
  expect(text).toBeInTheDocument();
  expect(selection.toString()).toContain("echo item-1");
  selection.removeAllRanges();
});

test("a late failure reappears even when the held positions did not change", async () => {
  const chat = await mountList(timelinePage([command(1), command(2), command(3)], 1));
  expect(chat.drawn()).toEqual([1]);
  await chat.push(command(2, true));
  expect(group()).toHaveTextContent("실패 1회");
  expect(chat.drawn()).toEqual([1, 2]);
});

test("a saved place inside an unseen group reopens the exact tool and keeps its offset", async () => {
  savePlace("a", false, { position: 2, offset: 25, last: 30, atMs: 1 });
  const chat = await mountList(timelinePage([command(1), command(2), command(3), ...answerRows(4, 30)], 1));
  await frames(5);
  expect(group()).toHaveAttribute("aria-expanded", "true");
  expect(screen.getByText(/echo item-2/)).toBeVisible();
  expect(chat.top()).toEqual({ position: 2, inside: 25 });
});

function selectAcrossTools() {
  const from = screen.getByText("r1");
  const to = screen.getByText("r4");
  getSelection()!.setBaseAndExtent(from, 0, to, to.childNodes.length);
  document.dispatchEvent(new Event("selectionchange"));
  return from;
}

test("copy across a collapsed group includes the visible summary only", async () => {
  await mountList(timelinePage([answerRow(1), command(2), command(3), answerRow(4)], 1));
  const from = selectAcrossTools();
  const setData = vi.fn();
  fireEvent(from, createEvent.copy(from, { clipboardData: { setData } }));
  expect(setData).toHaveBeenCalledWith("text/plain", `r1\n\n${group().textContent}\n\nr4`);
});

test("completion never hides a selected call between two other rows", async () => {
  const live = { ...command(3), open: true };
  const chat = await mountList(timelinePage([answerRow(1), command(2), live, answerRow(4)], 1));
  selectAcrossTools();
  await chat.push(command(3));
  expect(group()).toHaveAttribute("aria-expanded", "true");
  expect(getSelection()?.toString()).toContain("echo item-2");
  expect(getSelection()?.toString()).toContain("echo item-3");
});

const commands = (first: number, count: number) => Array.from({ length: count }, (_, i) => command(first + i));

test("a compact tail keeps the older approval and answer instead of fetching the same page again", async () => {
  const chat = await mountList(timelinePage(commands(3, 300), 1, true));
  await chat.asked(2);
  expect(chat.params().at(-1)).toMatchObject({ before: 3 });
  await chat.reply(timelinePage([answerRow(1), requestRow(2)], 1));
  expect(chat.drawn()).toEqual([1, 2, 3]);
  expect(group()).toHaveTextContent("명령 300회");
  const text = screen.getByText("r1");
  getSelection()!.selectAllChildren(text);
  document.dispatchEvent(new Event("selectionchange"));
  await chat.push(command(303));
  expect(getSelection()?.toString()).toBe("r1");
  expect(chat.drawn()).toEqual([1, 2, 3]);
  expect(chat.reads()).toHaveLength(3);
  fireEvent.click(group());
  expect(chat.drawn().length).toBeLessThan(25);
  expect(chat.drawn()).toContain(2);
  expect(getSelection()?.toString()).toBe("r1");
});

test("a very long folded page advances explicitly without an automatic read loop", async () => {
  const chat = await mountList(timelinePage(commands(103, 300), 1, true));
  await chat.asked(2);
  await chat.reply(timelinePage(commands(3, 100), 1, true));
  await frames(3);
  expect(chat.reads()).toHaveLength(2);
  fireEvent.click(screen.getByRole("button", { name: "이전 내용 보기" }));
  await chat.asked(3);
  expect(chat.params().at(-1)).toMatchObject({ before: 3 });
  await chat.reply(timelinePage([answerRow(1), requestRow(2)], 1));
  await frames(4);
  expect(chat.drawn()).toEqual([1, 2, 3]);
  expect(chat.log().querySelector('[data-row="2"]')).toHaveFocus();
  expect(chat.reads()).toHaveLength(3);
});
