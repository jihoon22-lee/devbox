import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { BottomPanel, registerBottomTab } from "../shell/BottomPanel";
import { CommandPalette } from "../shell/CommandPalette";
import { useCommands } from "../shell/commands";
import { useLayout } from "../shell/layout";
import { SectionLayout } from "../shell/SectionLayout";
import { TooltipProvider, useToasts } from "../ui";
import { Area } from "./Area";
import type { PaneKinds } from "./kinds";
import { activePane, focusPane } from "./layout";
import { openTarget } from "./open";
import { changeLayout, resetWorkbench, useWorkbench } from "./store";
import { targetKey } from "./target";
import { fakeKinds, renderArea, run, section, Wired } from "./test-kinds";

beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
});
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCommands.setState({ items: new Map() });
  useLayout.setState({ bottomOpen: false });
});

const open = (...args: Parameters<typeof openTarget>) => act(() => void openTarget(...args));
const layout = () => useWorkbench.getState().layout;
const front = () => targetKey(activePane(layout())!);
const recent = () => layout().recent.map((id) => layout().tabs.find((tab) => tab.id === id)!.focused);
const field = (name: string) => screen.getByRole("textbox", { name: `${name} 입력` });
/** `false` when the app took the key. */
const press = (init: KeyboardEventInit) => fireEvent.keyDown(document.activeElement!, init);
const ctrlTab = (shift = false) => press({ key: "Tab", code: "Tab", ctrlKey: true, shiftKey: shift });
const letGo = () => fireEvent.keyUp(document.activeElement!, { key: "Control", code: "ControlLeft" });
/** Three tabs used in the order given, with the focus in the field of the last one. */
function three() {
  renderArea();
  for (const id of ["A", "B", "C"]) open(run(id));
  act(() => field("C").focus());
}

test("Ctrl+Tab goes through the recent tabs while Ctrl is held, and settles when it is let go", () => {
  three();
  expect(ctrlTab()).toBe(false);
  expect(front()).toBe("run:B");
  expect(section("run:B")).toHaveFocus();
  ctrlTab();
  expect(front()).toBe("run:A");
  expect(section("run:A")).toHaveFocus();
  letGo();
  expect(recent()).toEqual(["run:A", "run:C", "run:B"]);
  ctrlTab();
  letGo();
  expect(front()).toBe("run:C");
});

test("Ctrl+Shift+Tab goes the other way, and a window that loses the focus settles the cycle", () => {
  three();
  ctrlTab(true);
  expect(front()).toBe("run:A");
  act(() => void window.dispatchEvent(new Event("blur")));
  expect(recent()).toEqual(["run:A", "run:C", "run:B"]);
});

test("one tab: Ctrl+Tab changes nothing and does not reach the program", () => {
  renderArea();
  open(run("A"));
  const before = layout();
  expect(ctrlTab()).toBe(false);
  expect(layout()).toBe(before);
});

test("Ctrl+PageUp and Ctrl+PageDown walk the row and wrap at its ends", () => {
  three();
  press({ code: "PageDown", ctrlKey: true });
  expect(front()).toBe("run:A");
  expect(section("run:A")).toHaveFocus();
  press({ code: "PageUp", ctrlKey: true });
  expect(front()).toBe("run:C");
  press({ code: "PageUp", ctrlKey: true });
  expect(front()).toBe("run:B");
});

test("Ctrl+Alt+arrows go to the pane on that side; with none there the key is still taken", () => {
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  act(() => field("B").focus());
  expect(press({ code: "ArrowLeft", ctrlKey: true, altKey: true })).toBe(false);
  expect(front()).toBe("run:A");
  expect(section("run:A")).toHaveFocus();
  const before = layout();
  for (const code of ["ArrowLeft", "ArrowUp", "ArrowDown"])
    expect(press({ code, ctrlKey: true, altKey: true })).toBe(false);
  expect(layout()).toBe(before);
});

test("Ctrl+Shift+E, D and W split and close the active pane", () => {
  renderArea();
  open(run("A"));
  press({ code: "KeyE", ctrlKey: true, shiftKey: true });
  press({ code: "KeyD", ctrlKey: true, shiftKey: true });
  expect(document.querySelectorAll("[data-pane-target]")).toHaveLength(3);
  press({ code: "KeyW", ctrlKey: true, shiftKey: true });
  expect(document.querySelectorAll("[data-pane-target]")).toHaveLength(2);
});

test("in the bottom panel the pane keys do nothing and are not sent to its shell", () => {
  const off = registerBottomTab({
    id: "terminal",
    label: "터미널",
    render: () => (
      <div data-keyscope="terminal">
        <input aria-label="하단 셸" />
      </div>
    ),
  });
  useLayout.setState({ bottomOpen: true, bottomTab: "terminal" });
  render(
    <Wired>
      <TooltipProvider>
        <Area kinds={fakeKinds} />
        <BottomPanel />
      </TooltipProvider>
    </Wired>,
  );
  open(run("A"));
  open(run("B"), { place: "right" });
  act(() => screen.getByRole("textbox", { name: "하단 셸" }).focus());
  const before = layout();
  for (const code of ["KeyW", "KeyE", "KeyD"]) expect(press({ code, ctrlKey: true, shiftKey: true })).toBe(false);
  expect(layout()).toBe(before);
  off();
});

test("every key of the table is a command with keys, and the menu commands are there too", () => {
  renderArea();
  const listed = useCommands
    .getState()
    .list()
    .map((command) => [command.label, command.keys?.join("+"), command.pane]);
  expect(listed).toEqual([
    ["새 탭", undefined, true],
    ["오른쪽 분할", "Ctrl+Shift+E", true],
    ["아래 분할", "Ctrl+Shift+D", true],
    ["칸 닫기", "Ctrl+Shift+W", true],
    ["최근 탭", "Ctrl+Tab", true],
    ["이전 최근 탭", "Ctrl+Shift+Tab", true],
    ["왼쪽 탭", "Ctrl+PageUp", true],
    ["오른쪽 탭", "Ctrl+PageDown", true],
    ["왼쪽 칸으로", "Ctrl+Alt+←", true],
    ["오른쪽 칸으로", "Ctrl+Alt+→", true],
    ["위 칸으로", "Ctrl+Alt+↑", true],
    ["아래 칸으로", "Ctrl+Alt+↓", true],
    ["다음 영역으로", "F6", true],
    ["이전 영역으로", "Shift+F6", true],
    ["터미널에서 다음 영역으로", "Ctrl+F6", true],
    ["터미널에서 이전 영역으로", "Ctrl+Shift+F6", true],
    ["칸 메뉴 열기", undefined, true],
    ["탭 메뉴 열기", undefined, true],
  ]);
});

function WithPalette({ kinds }: { kinds: PaneKinds }) {
  const [shown, setShown] = useState(false);
  return (
    <Wired>
      <TooltipProvider>
        <button type="button" onClick={() => setShown(true)}>
          명령
        </button>
        <Area kinds={kinds} />
        <CommandPalette open={shown} onOpenChange={setShown} />
      </TooltipProvider>
    </Wired>
  );
}
async function choose(label: string) {
  act(() => screen.getByRole("button", { name: "명령" }).click());
  act(() => screen.getByRole("option", { name: new RegExp(`^${label}`) }).click());
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 30)));
}

test("a palette command opens the menu of the active pane, or of its tab when the pane is alone", async () => {
  render(<WithPalette kinds={fakeKinds} />);
  open(run("A"));
  await choose("칸 메뉴 열기");
  // Only the tab menu moves its tab.
  expect(screen.getByRole("menuitem", { name: "왼쪽으로 옮기기" })).toBeInTheDocument();
  expect(screen.getByRole("menu")).toContainElement(document.activeElement as HTMLElement);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 30)));
  expect(screen.getByRole("tab")).toHaveFocus();

  open(run("B"), { place: "right" });
  await choose("칸 메뉴 열기");
  expect(screen.getByRole("menuitem", { name: "칸 옮기기…" })).toBeInTheDocument();
  expect(screen.getByRole("menu")).toContainElement(document.activeElement as HTMLElement);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 30)));
  expect(section("run:B")).toHaveFocus();

  await choose("탭 메뉴 열기");
  expect(screen.getByRole("menuitem", { name: "왼쪽으로 옮기기" })).toBeInTheDocument();
});

test("a recent-tab command from the palette settles at once", async () => {
  render(<WithPalette kinds={fakeKinds} />);
  open(run("A"));
  open(run("B"));
  await choose("최근 탭");
  expect(recent()).toEqual(["run:A", "run:B"]);
  expect(section("run:A")).toHaveFocus();
});

test("the palette closes no pane when the active one changed after it opened", async () => {
  useToasts.setState({ items: [] });
  render(<WithPalette kinds={fakeKinds} />);
  open(run("A"));
  open(run("B"), { place: "right" });
  act(() => screen.getByRole("button", { name: "명령" }).click());
  act(() => void changeLayout((now) => focusPane(now, "run:A")));
  act(() => screen.getByRole("option", { name: /^칸 닫기/ }).click());
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 30)));
  expect(document.querySelectorAll("[data-pane-target]")).toHaveLength(2);
  expect(useToasts.getState().items.map((item) => item.title)).toEqual(["현재 칸이 바뀌어 실행하지 않았습니다"]);
});

/** The palette with a list beside the body: the focus is where the user left it when it opens. */
function WithList() {
  const [shown, setShown] = useState(false);
  return (
    <Wired>
      <TooltipProvider>
        <button type="button" onClick={() => setShown(true)}>
          명령
        </button>
        <SectionLayout list={<button type="button">목록 항목</button>}>
          <Area kinds={fakeKinds} />
        </SectionLayout>
        <CommandPalette open={shown} onOpenChange={setShown} />
      </TooltipProvider>
    </Wired>
  );
}
function split() {
  render(<WithList />);
  open(run("A"));
  open(run("B"), { place: "right" });
}

test("a pane closed from the palette hands the focus it held to the pane that stays", async () => {
  split();
  act(() => field("B").focus());
  await choose("칸 닫기");
  expect(section("run:A")).toHaveFocus();
});

test("a pane closed from the palette that was opened from the list leaves the focus there", async () => {
  split();
  const item = screen.getByRole("button", { name: "목록 항목" });
  act(() => item.focus());
  await choose("칸 닫기");
  expect(section("run:A")).not.toBeNull();
  expect(section("run:B")).toBeNull();
  expect(item).toHaveFocus();
});

test("a side or area command from the palette leaves the focus where it went", async () => {
  split();
  act(() => field("A").focus());
  await choose("오른쪽 칸으로");
  expect(section("run:B")).toHaveFocus();
  // Past the pane, with no bottom panel, the next area is the list.
  await choose("다음 영역으로");
  expect(screen.getByRole("button", { name: "목록 항목" })).toHaveFocus();
});
