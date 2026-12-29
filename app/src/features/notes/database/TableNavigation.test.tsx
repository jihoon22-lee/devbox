import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Profiler } from "react";
import type { Field, Row } from "../../../rpc/gen/rpc";
import { PaneContext } from "../../../workbench/pane";
import { resetWorkbench } from "../../../workbench/store";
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
  resetWorkbench();
  vi.unstubAllGlobals();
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
test.each(["edit", "read"])("a focused row stays in the %s viewport after the grid scrolls", (mode) => {
  const page = (items: Row[]) => (
    <div data-preview="off">
      <section className="cm-scroller" />
      <section className={mode === "edit" ? "cm-scroller" : undefined} tabIndex={-1}>
        <div data-preview={mode === "read" ? "" : undefined}>{grid(items)}</div>
      </section>
    </div>
  );
  const { rerender } = render(page(rows));
  const box = screen.getByRole("grid");
  const note = box.closest("section")!;
  const zoom = mode === "edit" ? 1.5 : 1;
  Object.defineProperties(note, {
    clientHeight: { value: 160 },
    clientTop: { value: 2 },
    currentCSSZoom: { value: zoom },
  });
  note.scrollTop = 20;
  note.scrollLeft = 17;
  // 48px of note content before the grid, then its sticky 32px header.
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this === note) return new DOMRect(0, 100, 600, 164 * zoom);
    if (this.getAttribute("role") !== "gridcell") return new DOMRect();
    const row = Number(this.parentElement!.getAttribute("aria-rowindex")) - 1;
    const y = 2 + 48 + row * 32 - note.scrollTop - box.scrollTop;
    return new DOMRect(0, 100 + y * zoom, 200, 32 * zoom);
  });
  enter();
  key("ArrowDown");
  selected(1, 0);
  expect(note.scrollTop).toBe(20);
  key("PageDown");
  selected(10, 0);
  expect([box.scrollTop, note.scrollTop]).toEqual([64, 208]);
  key("Home", true);
  selected(0, 0);
  expect([box.scrollTop, note.scrollTop]).toEqual([0, 80]);
  key("End", true);
  selected(999, 2);
  expect([box.scrollTop, note.scrollTop]).toEqual([31712, 208]);
  expect(note.scrollLeft).toBe(17);
  expect(note.previousElementSibling!.scrollTop).toBe(0);

  act(() => note.focus());
  rerender(page(rows.toReversed()));
  expect(note).toHaveFocus();
  expect(note.scrollTop).toBe(208);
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

test.each([
  { top: 0, count: 1000, first: 0, last: 15 },
  { top: 3200, count: 1000, first: 100, last: 115 },
  { top: 3200, count: 45, first: 29, last: 44 },
])("the first commit on return covers the saved viewport at $top with $count rows", ({ top, count, first, last }) => {
  // The sticky header and 16 rows fit. The initial fallback covers only nine rows and overscan.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(544);
  const pane = { id: 1, active: true, holdsFocus: () => false };
  const initial = render(<PaneContext.Provider value={pane}>{grid(rows)}</PaneContext.Provider>);
  const box = screen.getByRole("grid");
  box.scrollTop = top;
  box.scrollLeft = 100;
  fireEvent.scroll(box);
  initial.unmount();

  // jsdom sends no scroll event when the layout effect restores the DOM offsets.
  const commits: number[][] = [];
  const record = () => {
    const mounted = document.querySelectorAll('[role="grid"] [aria-rowindex]');
    commits.push(Array.from(mounted, (row) => Number(row.getAttribute("aria-rowindex")) - 2));
  };
  render(
    <PaneContext.Provider value={pane}>
      <Profiler id="table" onRender={record}>
        {grid(rows.slice(0, count))}
      </Profiler>
    </PaneContext.Provider>,
  );
  expect(commits[0]).toEqual(expect.arrayContaining([first, last]));
  const restored = screen.getByRole("grid");
  expect(restored.scrollLeft).toBe(100);
  if (count === rows.length) expect(restored.scrollTop).toBe(top);
});

function watchSizes() {
  const observers: Observer[] = [];
  class Observer implements ResizeObserver {
    readonly targets = new Set<Element>();
    constructor(readonly notify: ResizeObserverCallback) {
      observers.push(this);
    }
    observe(target: Element) {
      this.targets.add(target);
    }
    unobserve(target: Element) {
      this.targets.delete(target);
    }
    disconnect() {
      this.targets.clear();
    }
  }
  vi.stubGlobal("ResizeObserver", Observer);
  return (target: Element) => {
    const contentRect = new DOMRect(0, 0, target.clientWidth, target.clientHeight);
    for (const observer of observers) {
      if (observer.targets.has(target)) observer.notify([{ target, contentRect } as ResizeObserverEntry], observer);
    }
  };
}

test.each([
  { detached: false, late: false },
  { detached: true, late: false },
  { detached: false, late: true },
  { detached: true, late: true },
])("a taller grid clamps the saved top without a scroll event, detached=$detached late=$late", ({ detached, late }) => {
  const pane = { id: 1, active: true, holdsFocus: () => false };
  const items = rows.slice(0, 18);
  const table = <PaneContext.Provider value={pane}>{grid(items)}</PaneContext.Provider>;
  const initial = render(table);
  const box = screen.getByRole("grid");
  box.scrollTop = 288;
  fireEvent.scroll(box);
  initial.unmount();

  // The header and all 18 rows now fit. A new element already at zero emits no scroll event.
  const resize = watchSizes();
  const height = vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(detached || late ? 0 : 608);
  const write = vi.spyOn(Element.prototype, "scrollTop", "set").mockImplementation(() => {});
  const host = document.createElement("div");
  host.dataset.databaseHost = "";
  if (!detached) document.body.append(host);
  render(table, { container: host });
  if (detached) {
    if (!late) height.mockReturnValue(608);
    document.body.append(host);
    act(() => {
      host.dispatchEvent(new Event("db-placed"));
    });
  }
  const restored = screen.getByRole("grid");
  if (late) {
    // Even placement left the grid at zero height. Only its observer sees the first real size.
    write.mockClear();
    height.mockReturnValue(608);
    act(() => resize(restored));
    expect(write).not.toHaveBeenCalled();
  }
  expect(restored.scrollTop).toBe(0);
  expect(screen.getAllByRole("row")).toHaveLength(items.length + 1);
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
