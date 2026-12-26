import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { act, fireEvent, screen } from "@testing-library/react";
import { beginDrag, useDrag } from "./drag";
import { type Pane, pinTab } from "./layout";
import { closeTargets, openTarget } from "./open";
import { resetWorkbench, useWorkbench } from "./store";
import { targetKey } from "./target";
import { change, mounts, renderArea, run, section } from "./test-kinds";
import s from "./workbench.module.css";

// The fake panes have no terminal. Avoid probing canvas when the real pane registry loads.
vi.mock("../features/terminal/TerminalView", () => ({ TerminalView: () => null }));

const box = (x: number, y: number, width: number, height: number) =>
  ({ x, y, width, height, left: x, top: y, right: x + width, bottom: y + height, toJSON() {} }) as DOMRect;
/** How much of the row is in view; tabs past it have overflowed under the buttons. */
let listed = 800;
/** The row of tabs is 30 high with 100 per tab; the body below is 800 by 600, its panes side by side. */
function layOut() {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (this.hasAttribute("data-drop-tabs")) return box(0, 0, 800, 30);
    if (this.getAttribute("role") === "tablist") return box(0, 0, listed, 30);
    if (this.querySelector(":scope > [data-tab-id]")) {
      const all = [...document.querySelectorAll("[data-tab-id]")];
      return box(all.indexOf(this.firstElementChild!) * 100, 0, 100, 30);
    }
    if (this.hasAttribute("data-pane-target")) {
      const panes = [...document.querySelectorAll("[data-pane-target]")];
      const width = 800 / panes.length;
      return box(panes.indexOf(this) * width, 30, width, 600);
    }
    return box(0, 0, 800, 630);
  });
}

beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
});
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  mounts.clear();
  listed = 800;
  layOut();
});

const open = (...args: Parameters<typeof openTarget>) => act(() => void openTarget(...args));
const layout = () => useWorkbench.getState().layout;
const shape = (pane: Pane): string =>
  pane.kind === "leaf" ? targetKey(pane.target) : `${pane.dir}(${shape(pane.a)} ${shape(pane.b)})`;
const shapes = () => layout().tabs.map((tab) => shape(tab.root));
const tab = (index: number) => screen.getAllByRole("tab")[index]!;
const at = (x: number, y: number) => ({ pointerId: 1, button: 0, clientX: x, clientY: y });
const press = (node: Element, x: number, y: number) => fireEvent.pointerDown(node, at(x, y));
const move = (x: number, y: number) => fireEvent.pointerMove(window, at(x, y));
/** The release and the click a browser sends after it. */
function release(node: Element, x: number, y: number) {
  fireEvent.pointerUp(window, at(x, y));
  fireEvent.click(node, { detail: 1 });
}
function two() {
  renderArea();
  open(run("A"));
  open(run("B"));
  open(run("A"));
}

test("a press that moves 4px opens the tab; 6px onto the left edge of a pane puts the tab there", () => {
  two();
  press(tab(1), 150, 10);
  move(154, 10);
  release(tab(1), 154, 10);
  expect(layout().active).toBe(layout().tabs[1]!.id);
  expect(shapes()).toEqual(["run:A", "run:B"]);

  act(() => tab(0).click());
  const mounted = mounts.get("A");
  press(tab(1), 150, 10);
  move(150, 16);
  expect(useDrag.getState().dragged).toEqual({ tab: layout().tabs[1]!.id });
  move(20, 300);
  expect(useDrag.getState().drop).toEqual({ beside: "run:A", edge: "left" });
  expect(document.querySelector("[data-drop-mark]")).not.toBeNull();
  release(tab(1), 20, 300);
  expect(shapes()).toEqual(["row(run:B run:A)"]);
  expect(layout().tabs[0]!.focused).toBe("run:B");
  expect(section("run:B")).toHaveFocus();
  expect(mounts.get("A")).toBe(mounted);
  expect(document.querySelector("[data-drop-overlay]")).toBeNull();
});

test("the click that ends a drag does not open the tab, and a later click does", () => {
  two();
  const before = layout();
  press(tab(1), 150, 10);
  move(170, 10);
  release(tab(1), 170, 10);
  expect(layout()).toBe(before);
  act(() => tab(1).click());
  expect(layout().active).toBe(before.tabs[1]!.id);
});

test("tabs move to the place they are dropped at, in both directions; either side of itself changes nothing", () => {
  renderArea();
  open(run("A"));
  open(run("B"));
  open(run("C"));
  const before = layout();
  for (const x of [110, 190]) {
    press(tab(1), 150, 10);
    move(x, 20);
    move(x, 10);
    release(tab(1), x, 10);
    expect(layout()).toBe(before);
  }
  press(tab(0), 50, 10);
  move(260, 10);
  release(tab(0), 260, 10);
  expect(shapes()).toEqual(["run:B", "run:C", "run:A"]);
  press(tab(2), 250, 10);
  move(10, 10);
  release(tab(2), 10, 10);
  expect(shapes()).toEqual(["run:A", "run:B", "run:C"]);
});

test("a pinned tab dropped among the others stays at the end of the pinned ones", () => {
  renderArea();
  open(run("A"));
  open(run("B"));
  open(run("C"));
  open(run("D"));
  change((now) => pinTab(pinTab(now, now.tabs[0]!.id, true), now.tabs[1]!.id, true));
  press(tab(0), 50, 10);
  move(360, 10);
  release(tab(0), 360, 10);
  expect(shapes()).toEqual(["run:B", "run:A", "run:C", "run:D"]);
  expect(layout().tabs.map((one) => !!one.pinned)).toEqual([true, true, false, false]);
});

test("a pane head drags its pane beside another, or into the row of tabs", () => {
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  const before = new Map(mounts);
  const head = () => section("run:B")!.querySelector("header")!;
  press(head(), 500, 40);
  move(200, 620);
  release(head(), 200, 620);
  expect(shapes()).toEqual(["column(run:A run:B)"]);
  expect(section("run:B")).toHaveFocus();
  expect(mounts).toEqual(before);
  press(head(), 500, 340);
  move(10, 10);
  release(head(), 10, 10);
  expect(shapes()).toEqual(["run:B", "run:A"]);
  expect(section("run:B")).toHaveFocus();
});

test("a press on a button of a pane head starts no drag", () => {
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  press(screen.getAllByRole("button", { name: "실행 칸 닫기" })[1]!, 500, 40);
  move(20, 300);
  expect(useDrag.getState().dragged).toBeUndefined();
});

test.each([
  ["Escape", () => fireEvent.keyDown(window, { key: "Escape" })],
  ["a cancelled pointer", () => fireEvent.pointerCancel(window, at(20, 300))],
  ["a window that loses the focus", () => fireEvent.blur(window)],
])("%s leaves the very same layout, also after the release", (_name, stop) => {
  two();
  const before = layout();
  press(tab(1), 150, 10);
  move(20, 300);
  act(() => void stop());
  expect(useDrag.getState()).toEqual({});
  move(30, 300);
  release(tab(1), 20, 300);
  expect(layout()).toBe(before);
});

test("closing what is dragged ends the drag", () => {
  two();
  press(tab(1), 150, 10);
  move(20, 300);
  act(() => void closeTargets(["run:B"]));
  expect(useDrag.getState()).toEqual({});
  const after = layout();
  release(tab(0), 20, 300);
  expect(layout()).toBe(after);
});

test("only the main button begins a drag", () => {
  two();
  beginDrag({ button: 2 } as never, { tab: layout().tabs[0]!.id });
  move(20, 300);
  expect(useDrag.getState()).toEqual({});
});

test("a right press during a drag ends it without a menu", () => {
  two();
  const before = layout();
  press(tab(1), 150, 10);
  move(20, 300);
  fireEvent.contextMenu(tab(1), at(20, 300));
  expect(useDrag.getState()).toEqual({});
  expect(screen.queryByRole("menu")).toBeNull();
  release(tab(1), 20, 300);
  expect(layout()).toBe(before);
});

test("a drag leaves the text the user had selected", () => {
  two();
  const text = document.body.appendChild(document.createElement("p"));
  text.textContent = "고른 글";
  window.getSelection()!.selectAllChildren(text);
  press(tab(1), 150, 10);
  move(20, 300);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(window.getSelection()!.toString()).toBe("고른 글");
  text.remove();
});

test("tabs hidden past the end of the row do not count: right of the row is the end", () => {
  renderArea();
  for (const id of ["A", "B", "C", "D", "E"]) open(run(id));
  listed = 150;
  press(tab(0), 50, 10);
  move(200, 10);
  expect(useDrag.getState().drop).toEqual({ index: 4 });
  const mark = document.querySelector<HTMLElement>("[data-drop-mark]")!;
  expect((Number.parseFloat(mark.style.left) / 100) * 800).toBeLessThanOrEqual(150);
  release(tab(0), 200, 10);
  expect(shapes()).toEqual(["run:B", "run:C", "run:D", "run:E", "run:A"]);
});

test.each([
  ["the menu key", { key: "ContextMenu" }],
  ["Shift+F10", { key: "F10", shiftKey: true }],
])("%s during a drag ends it without a menu", (_name, key) => {
  two();
  const before = layout();
  press(tab(1), 150, 10);
  move(20, 300);
  fireEvent.keyDown(tab(1), key);
  expect(useDrag.getState()).toEqual({});
  expect(screen.queryByRole("menu")).toBeNull();
  release(tab(1), 20, 300);
  expect(layout()).toBe(before);
});

test("a right press before the drag has begun opens the menu, and no drag starts under it", () => {
  two();
  press(tab(1), 150, 10);
  fireEvent.contextMenu(tab(1), at(150, 10));
  expect(screen.getByRole("menu")).toBeInTheDocument();
  move(20, 300);
  expect(useDrag.getState()).toEqual({});
});

/** An isolated panel also holds an editor's popups under the bottom shell. */
test("the panel is isolated only while something is dragged", () => {
  const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "workbench.module.css"), "utf8");
  // Such a rule on the area has the browser style every element in it again when one comes or goes.
  expect(css).not.toContain(".area:has(");
  const rules = [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{[^{}]*isolation:\s*isolate/g)];
  expect(rules).toHaveLength(1);
  const selector = rules[0]![1]!.trim().replace(/\.([a-z][\w-]*)/g, (_, name: string) => `.${s[name]}`);
  two();
  const panel = screen.getByRole("tabpanel");
  expect(panel.matches(selector)).toBe(false);
  press(tab(1), 150, 10);
  move(20, 300);
  expect(panel.matches(selector)).toBe(true);
  release(tab(1), 20, 300);
  expect(screen.getByRole("tabpanel").matches(selector)).toBe(false);
});

test("the menu key before the drag has begun opens the menu, and no drag starts under it", () => {
  two();
  press(tab(1), 150, 10);
  fireEvent.keyDown(tab(1), { key: "ContextMenu" });
  expect(screen.getByRole("menu")).toBeInTheDocument();
  move(20, 300);
  expect(useDrag.getState()).toEqual({});
});

/** Windows sends the menu key's `contextmenu` at its release. */
test.each([
  ["the menu key", { key: "ContextMenu" }],
  ["Shift+F10", { key: "F10", shiftKey: true }],
])("the release of %s that ended a drag is cancelled too, once", (_name, key) => {
  two();
  press(tab(1), 150, 10);
  move(20, 300);
  fireEvent.keyDown(tab(1), key);
  expect(fireEvent.keyUp(tab(1), { key: key.key })).toBe(false);
  expect(fireEvent.keyUp(tab(1), { key: key.key })).toBe(true);
});
