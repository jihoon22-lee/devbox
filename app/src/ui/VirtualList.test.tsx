import { fireEvent, render, screen } from "@testing-library/react";
import { VirtualList } from "./VirtualList";

test("renders a bounded window of a large list and reports the scroll boundary", () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(240);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  Object.defineProperty(HTMLElement.prototype, "scrollTo", { configurable: true, value: vi.fn() });
  const boundary = vi.fn();
  render(
    <VirtualList
      items={Array.from({ length: 10_000 }, (_, i) => i)}
      onAtBottomChange={boundary}
      renderItem={(value) => <span data-testid="row">{value}</span>}
    />,
  );
  expect(screen.getAllByTestId("row").length).toBeLessThan(40);
  const list = screen.getByRole("log");
  Object.defineProperties(list, {
    scrollHeight: { configurable: true, value: 240_000 },
    clientHeight: { configurable: true, value: 240 },
    scrollTop: { configurable: true, writable: true, value: 100 },
  });
  fireEvent.scroll(list);
  expect(boundary).toHaveBeenLastCalledWith(false);
  list.scrollTop = 240_000 - 240;
  fireEvent.scroll(list);
  expect(boundary).toHaveBeenLastCalledWith(true);
});

test("each new `startAt` puts its row at the top, not while following, and the top row is reported", () => {
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(240);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(800);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(240);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(2400);
  const scrollTo = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "scrollTo", { configurable: true, value: scrollTo });
  const items = Array.from({ length: 100 }, (_, i) => i);
  const onTop = vi.fn();
  const list = (startAt?: { index: number }, follow = false) => (
    <VirtualList items={items} follow={follow} startAt={startAt} onTopChange={onTop} renderItem={(i) => i} />
  );
  const view = render(list({ index: 20 }));
  expect(scrollTo).toHaveBeenLastCalledWith(expect.objectContaining({ top: 480 }));
  const startAt = { index: 30 };
  view.rerender(list(startAt));
  expect(scrollTo).toHaveBeenLastCalledWith(expect.objectContaining({ top: 720 }));
  scrollTo.mockClear();
  view.rerender(list(startAt));
  expect(scrollTo).not.toHaveBeenCalled();
  view.rerender(list({ index: 5 }, true));
  expect(scrollTo).not.toHaveBeenCalledWith(expect.objectContaining({ top: 120 }));
  const element = screen.getByRole("log");
  Object.defineProperty(element, "scrollTop", { configurable: true, writable: true, value: 731.6 });
  fireEvent.scroll(element);
  expect(onTop).toHaveBeenLastCalledWith(30);
});

test("a row known by its key keeps its place and its element while others come and go above it", () => {
  let top = 0;
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(240);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  vi.spyOn(Element.prototype, "scrollTop", "get").mockImplementation(() => top);
  vi.spyOn(Element.prototype, "scrollTop", "set").mockImplementation((next: number) => void (top = next));
  const known = (item: string) => item;
  const list = (items: string[]) => (
    <VirtualList items={items} rowHeight={24} itemKey={known} renderItem={(item) => <button>{item}</button>} />
  );
  const items = Array.from({ length: 100 }, (_, i) => `row ${i}`);
  const view = render(list(items));
  const row = screen.getByRole("button", { name: "row 4" });
  // At the top what comes is seen.
  view.rerender(list(["new", ...items]));
  expect(top).toBe(0);
  expect(screen.getByRole("button", { name: "row 4" })).toBe(row);
  // Half a row past row 3, which has the new one above it.
  top = 4 * 24 + 12;
  view.rerender(list(["newer", "new", ...items]));
  expect(top).toBe(5 * 24 + 12);
  view.rerender(list(items));
  expect(top).toBe(3 * 24 + 12);
  // The row at the top is gone itself: the one below it stays where it is.
  const fewer = items.filter((item) => item !== "row 3");
  view.rerender(list(fewer));
  expect(top).toBe(2 * 24 + 12);
  // It goes to the top itself: those below it stay, and the list does not go after it.
  const toTop = (from: string[], item: string) => [item, ...from.filter((other) => other !== item)];
  view.rerender(list(toTop(fewer, "row 2")));
  expect(top).toBe(2 * 24 + 12);
  // The same for the row right under the first one, where either of the two may have moved.
  view.rerender(list(items));
  top = 1 * 24 + 12;
  view.rerender(list(toTop(items, "row 1")));
  expect(top).toBe(1 * 24 + 12);
  // One from below goes to the top: it comes above all that is on screen.
  view.rerender(list(toTop(toTop(items, "row 1"), "row 50")));
  expect(top).toBe(2 * 24 + 12);
});
