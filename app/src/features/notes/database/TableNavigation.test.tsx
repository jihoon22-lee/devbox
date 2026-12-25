import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Field, Row } from "../../../rpc/gen/rpc";
import { useRowChanges } from "./rowChanges";
import { TableView } from "./TableView";
import { rowKey } from "./useDatabase";

const rows: Row[] = Array.from({ length: 1000 }, (_, i) => ({
  rev: null,
  id: String(i),
  title: "행 " + i,
  path: i + ".md",
  cells: { url: { value: "https://example.com", issue: null } },
  problem: null,
}));
const fields: Field[] = [
  { key: "name", type: "text", name: "이름" },
  { key: "url", type: "url", name: "주소" },
];
const open = vi.fn();
const grid = (items: Row[], columns = fields) => (
  <TableView
    view="all"
    fields={columns}
    groups={[{ option: null, rows: items, count: items.length, more: false }]}
    onOpen={open}
    more={vi.fn()}
  />
);
beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(600);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  open.mockClear();
  useRowChanges.setState({ changes: {}, confirmed: {}, blocked: undefined });
});
const key = (key: string, ctrlKey = false) => fireEvent.keyDown(document.activeElement!, { key, ctrlKey });
function selected(index: number, col: number) {
  const cell = screen.getByRole("grid").querySelector('[aria-selected="true"]')!;
  expect(cell).toHaveFocus();
  expect(cell.parentElement).toHaveAttribute("aria-rowindex", String(index + 2));
  expect(cell).toHaveAttribute("aria-colindex", String(col + 1));
}
function enter() {
  const first = screen.getByRole("grid").querySelector<HTMLElement>('[tabindex="0"]')!;
  act(() => first.focus());
}
test("the keys move one tab stop in a window of at most forty rows", () => {
  render(grid(rows));
  expect(screen.getAllByRole("row").length).toBeLessThanOrEqual(40);
  enter();
  selected(0, 0);
  key("ArrowDown");
  key("ArrowRight");
  selected(1, 1);
  key("End");
  selected(1, 2);
  key("ArrowLeft");
  key("ArrowUp");
  selected(0, 1);
  key("Home");
  selected(0, 0);
  key("PageDown");
  selected(9, 0);
  key("PageUp");
  selected(0, 0);
  key("End", true);
  selected(999, 2);
  key("Home", true);
  selected(0, 0);
  key("Enter");
  expect(open).toHaveBeenCalledWith("0.md");
});
test("focus follows a row and field through sorting, then takes the missing row's place", () => {
  const list = rows.slice(0, 8);
  const { rerender } = render(grid(list));
  enter();
  key("ArrowDown");
  key("ArrowRight");
  rerender(grid(list.toReversed(), fields.toReversed()));
  selected(6, 2);
  rerender(
    grid(
      list.toReversed().filter((row) => row.id !== "1"),
      fields.toReversed(),
    ),
  );
  selected(6, 2);
  key("Home");
  key("Enter");
  expect(open).toHaveBeenCalledWith("0.md");
});
test("paths disambiguate missing and repeated IDs", () => {
  const row = rows[0]!;
  expect(rowKey({ ...row, id: null })).toBe(row.path);
  expect(rowKey({ ...row, problem: { kind: "same_id", paths: [row.path] } })).toBe(row.path);
});
test("only web addresses have a button, and a row's text is inert", () => {
  const row = rows[0]!;
  render(
    grid([{ ...row, title: "<img>\u202E", cells: { url: { value: "javascript:alert(1)", issue: null } } }, rows[1]!]),
  );
  expect(screen.getAllByRole("button", { name: "열기" })).toHaveLength(1);
  expect(screen.getByText("<img>\\u202E")).toBeVisible();
  expect(screen.queryByRole("img")).toBeNull();
});

test("a new placement restores both scroll offsets and composition keys leave the cell alone", () => {
  const host = document.createElement("div");
  host.dataset.databaseHost = "";
  document.body.append(host);
  render(grid(rows), { container: host });
  enter();
  fireEvent.keyDown(document.activeElement!, { key: "ArrowDown", isComposing: true, keyCode: 229 });
  selected(0, 0);
  const box = screen.getByRole("grid");
  box.scrollTop = 256;
  box.scrollLeft = 100;
  fireEvent.scroll(box);
  host.remove();
  box.scrollLeft = 0;
  box.scrollTop = 0;
  document.body.append(host);
  host.dispatchEvent(new Event("db-placed"));
  expect([box.scrollTop, box.scrollLeft]).toEqual([256, 100]);
});

function partial(items: Row[], more: () => void) {
  return (
    <TableView
      view="all"
      fields={fields}
      groups={[{ option: null, rows: items, count: 257, more: true }]}
      onOpen={open}
      more={more}
    />
  );
}
test.each([0, 1])("a row sorted to a later page keeps column %i, Enter never opens its substitute", (column) => {
  const more = vi.fn();
  const { rerender } = render(partial(rows.slice(0, 256), more));
  enter();
  if (column) key("ArrowRight");
  const newPage = rows.slice(1, 257);
  rerender(partial(newPage, more));
  expect(screen.getByRole("grid")).toHaveFocus();
  key("Enter");
  expect(open).not.toHaveBeenCalled();
  expect(more).toHaveBeenCalledWith(null);
  rerender(grid([...newPage, rows[0]!]));
  selected(256, column);
  key("Home");
  key("Enter");
  expect(open).toHaveBeenCalledExactlyOnceWith("0.md");
});
test("a user can explicitly leave the unresolved selection", () => {
  const { rerender } = render(partial(rows.slice(0, 256), vi.fn()));
  enter();
  const next = rows.slice(1, 257);
  rerender(partial(next, vi.fn()));
  act(() => screen.getByRole("button", { name: "행 2" }).focus());
  rerender(grid([...next, rows[0]!]));
  key("ArrowRight");
  key("Home");
  key("Enter");
  expect(open).toHaveBeenCalledExactlyOnceWith("2.md");
});
test("removing the focused URL button returns focus to the cell, without taking it from elsewhere", () => {
  const before = grid([rows[0]!]);
  const after = grid([{ ...rows[0]!, cells: {} }]);
  const { rerender } = render(before);
  act(() => screen.getByRole("button", { name: "열기" }).focus());
  rerender(after);
  selected(0, 2);
  rerender(before);
  const other = document.body.appendChild(document.createElement("button"));
  act(() => {
    screen.getByRole("button", { name: "열기" }).focus();
    other.focus();
  });
  rerender(after);
  expect(other).toHaveFocus();
  other.remove();
});

test("Ctrl+Enter opens a web address from a focused cell only", () => {
  const visit = vi.spyOn(window, "open").mockReturnValue(null);
  render(grid([rows[0]!, { ...rows[1]!, cells: { url: { issue: null, value: "javascript:alert(1)" } } }]));
  enter();
  key("ArrowRight");
  key("ArrowRight");
  expect(document.activeElement).toHaveAttribute("aria-keyshortcuts", "Control+Enter");
  key("Enter", true);
  key("ArrowDown");
  key("Enter", true);
  expect(visit).toHaveBeenCalledExactlyOnceWith("https://example.com/", "_blank", "noopener,noreferrer");
});
